# -*- coding: utf-8 -*-
"""
sync_zip_rust E2E acceptance (PRD.md §7) — QA read-only-safe harness.
All fixtures live inside <cwd>/team_qa_e2e/_work/<run_id>/ ; never touches real user data.
"""
import os, sys, json, time, shutil, struct, socket, subprocess, zipfile, tempfile, urllib.request, traceback, re
from pathlib import Path

EXE = Path(__file__).resolve().parent.parent / "target" / "release" / "sync_zip_rust.exe"
BASE = Path(__file__).resolve().parent
REPORT = BASE / "report.md"
RUN_ID = time.strftime("run_%Y%m%d_%H%M%S")
WORK = BASE / "_work" / RUN_ID

RESULTS = []  # list of dict(id,title,prd,checks=[(ok,desc,evidence)])

def check(ok, desc, ev=""):
    return (bool(ok), desc, str(ev))

def esc(s):
    return str(s).replace("|", "\\|").replace("\r", "").replace("\n", "<br>")

# ---------------- generic helpers ----------------
def run_cli(*args, timeout=180):
    p = subprocess.run([str(EXE), *map(str, args)], capture_output=True, text=True,
                       encoding="utf-8", errors="replace", timeout=timeout)
    return p

def parse_json_out(p):
    try:
        return json.loads(p.stdout)
    except Exception:
        return None

def compare_cli(left, zpath, extra=()):
    p = run_cli("--compare", left, zpath, "--json", *extra)
    return p, parse_json_out(p)

def sync_cli(left, zpath, variant=None, versioning=False, extra=()):
    args = ["--sync", str(left), str(zpath)]
    if variant: args += ["--variant", variant]
    if versioning: args += ["--versioning"]
    args += list(extra)
    p = run_cli(*args)
    return p, parse_json_out(p)

def row_map(cmp_obj):
    return {r["path"]: r for r in (cmp_obj or {}).get("rows", [])}

def set_mtime(path, t):
    os.utime(path, (t, t))

def make_file(root, rel, data, mtime):
    p = Path(root) / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(data, str): data = data.encode("utf-8")
    p.write_bytes(data)
    set_mtime(p, mtime)
    return p

def invalidate_local_cache(left):
    """Local index cache (.sync_zip_rust/index.json) is keyed by directory mtime only.
    Remove it so a compare/sync re-scans the tree (QA workaround for in-place edits)."""
    idx = Path(left) / ".sync_zip_rust" / "index.json"
    if idx.exists(): idx.unlink()
    now = time.time()
    os.utime(str(left), (now, now))

def local_files(root):
    out = {}
    for dp, dn, fn in os.walk(root):
        dn[:] = [d for d in dn if d not in (".sync_zip_rust", ".sync_zip_rust_versions")]
        for f in fn:
            p = Path(dp) / f
            rel = p.relative_to(root).as_posix()
            out[rel] = p.read_bytes()
    return out

def create_zip(path, entries):
    """entries: dict name -> (bytes, date_time_tuple)"""
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, (data, dt) in entries.items():
            zi = zipfile.ZipInfo(name, date_time=dt)
            zi.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(zi, data)

def zip_infos(path):
    out = {}
    with zipfile.ZipFile(path) as z, open(path, "rb") as f:
        for zi in z.infolist():
            if zi.filename.endswith("/"):
                continue
            f.seek(zi.header_offset)
            hdr = f.read(30)
            sig, ver, flag, method, mt, md, crc, csize, usize, nlen, elen = struct.unpack("<IHHHHHIIIHH", hdr)
            f.seek(zi.header_offset + 30 + nlen + elen)
            raw = f.read(zi.compress_size)
            out[zi.filename] = {
                "size": zi.file_size, "crc": zi.CRC, "date_time": zi.date_time,
                "method": zi.compress_type, "csize": zi.compress_size, "raw": raw,
                "mtime": time.mktime(tuple(zi.date_time) + (0, 0, -1)),
            }
    return out

def rewrite_zip(zpath, mutate, default_dt=(2024, 5, 6, 12, 0, 0)):
    """mutate(dict name -> {'data':bytes,'dt':tuple}) in-place rewrite."""
    with zipfile.ZipFile(zpath) as z:
        entries = {}
        for zi in z.infolist():
            if zi.filename.endswith("/"): continue
            entries[zi.filename] = {"data": z.read(zi), "dt": tuple(zi.date_time)}
    mutate(entries)
    tmp = str(zpath) + ".py_tmp"
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as z:
        for name, e in entries.items():
            zi = zipfile.ZipInfo(name, date_time=e.get("dt", default_dt))
            zi.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(zi, e["data"])
    os.replace(tmp, zpath)

# ---------------- HTTP API helpers (for filter settings, not exposed on CLI) ----------------
def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p

class Server:
    def __init__(self):
        self.port = free_port()
        self.proc = None
    def __enter__(self):
        self.proc = subprocess.Popen([str(EXE), "--port", str(self.port), "--no-open"],
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                     text=True, encoding="utf-8", errors="replace")
        t0 = time.time()
        while time.time() - t0 < 15:
            try:
                with socket.create_connection(("127.0.0.1", self.port), timeout=0.5):
                    return self
            except OSError:
                time.sleep(0.2)
        raise RuntimeError("server failed to start on port %d" % self.port)
    def __exit__(self, *a):
        if self.proc:
            self.proc.terminate()
            try: self.proc.wait(timeout=5)
            except Exception: self.proc.kill()
    def post(self, path, obj):
        data = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}", data=data,
                                     headers={"Content-Type": "application/json"}, method="POST")
        op = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            with op.open(req, timeout=180) as r:
                return r.status, json.loads(r.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            body = e.read().decode("utf-8", "replace")
            try: return e.code, json.loads(body)
            except Exception: return e.code, {"raw": body}

def default_settings(**over):
    s = {
        "sync_variant": "two_way",
        "compare_variant": "time_size",
        "conflict_policy": "skip",
        "time_tolerance_secs": 2,
        "filter": {"include": [], "exclude": []},
        "zip": {"compression": "auto", "level": None, "usb_optimize": True,
                "keep_empty_dirs": False, "write_zip_backup": False},
        "versioning": False,
    }
    for k, v in over.items():
        if isinstance(v, dict) and isinstance(s.get(k), dict):
            s[k].update(v)
        else:
            s[k] = v
    return s

# ============================================================
# T1  PRD §7.1  mirror sync from empty zip, then re-compare all Equal
# ============================================================
def test_t1():
    d = WORK / "t1"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    files = {
        "hello.txt": b"hello world\n" * 200,
        "sub/a.txt": b"aaa-bbb-ccc" * 150,
        "sub/deep/rand.bin": bytes((i * 37 + 11) % 256 for i in range(5000)),
        "empty.txt": b"",
        "中文资料/说明.txt": "中文内容测试".encode("utf-8") * 40,
    }
    for rel, data in files.items():
        make_file(left, rel, data, t)
    create_zip(z, {})  # empty zip
    checks = []

    p, cmp0 = compare_cli(left, z)
    checks.append(check(p.returncode == 1 and cmp0 and cmp0["summary"]["only_left"] == len(files)
                        and cmp0["summary"]["only_right"] == 0,
                        "同步前 compare：空 zip 下全部文件为 only_left",
                        f"rc={p.returncode} summary={cmp0 and cmp0['summary']} stderr={p.stderr.strip()[:200]}"))

    p, summ = sync_cli(left, z, "mirror")
    checks.append(check(p.returncode == 0 and summ and summ["copied_l2r"] == len(files) and summ["zip_rebuilt"] is True,
                        "mirror 首次同步：复制全部文件并重建 zip（copied_l2r=5, zip_rebuilt=true）",
                        f"rc={p.returncode} summary={json.dumps(summ, ensure_ascii=False) if summ else p.stdout[:200]+p.stderr[:200]}"))

    zi = zip_infos(z)
    lf = local_files(left)
    checks.append(check(set(zi.keys()) == set(lf.keys()),
                        "zip 条目集合 == 本地文件集合",
                        f"zip={sorted(zi.keys())} local={sorted(lf.keys())}"))
    bad = []
    for rel, data in lf.items():
        e = zi.get(rel)
        if not e: bad.append(f"{rel}: missing"); continue
        crc = zipfile.crc32(data) & 0xffffffff
        mt = os.stat(left / rel).st_mtime
        if e["size"] != len(data): bad.append(f"{rel}: size {e['size']}!={len(data)}")
        if e["crc"] != crc: bad.append(f"{rel}: crc {e['crc']:08x}!={crc:08x}")
        if abs(e["mtime"] - mt) > 2: bad.append(f"{rel}: mtime diff {e['mtime']-mt}")
    checks.append(check(not bad, "每个条目 size / CRC32 / mtime(容差2s) 与本地一致", f"mismatches={bad} n={len(lf)}"))

    p, cmp1 = compare_cli(left, z)
    s = cmp1["summary"] if cmp1 else None
    checks.append(check(p.returncode == 0 and s and s["equal"] == s["total"] and s["total"] == len(files)
                        and s["only_left"] == 0 and s["only_right"] == 0 and s["left_newer"] == 0
                        and s["right_newer"] == 0 and s["conflict"] == 0,
                        "再次 compare：全部 Equal（only_left/right/conflict=0）",
                        f"rc={p.returncode} summary={s}"))
    return {"id": "T1", "title": "PRD §7.1 镜像同步：空 zip ↔ 本地文件夹", "prd": "§7.1",
            "checks": checks, "dir": str(d)}

# ============================================================
# T2  PRD §7.2  modify + mirror sync; untouched raw bytes unchanged; delete removes entry
# ============================================================
def test_t2():
    d = WORK / "t2"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t0 = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "keep.txt", b"KEEP-" + b"0123456789abcdef" * 300, t0)
    make_file(left, "modify.txt", b"OLD-" * 400, t0)
    make_file(left, "other.txt", b"OTHER-" + b"xyz" * 500, t0)
    make_file(left, "delme.txt", b"DELETE-ME" * 100, t0)
    create_zip(z, {})
    checks = []
    p, s1 = sync_cli(left, z, "mirror")
    before = zip_infos(z)
    checks.append(check(p.returncode == 0 and s1 and s1["copied_l2r"] == 4,
                        "基线 mirror 同步成功（4 文件）",
                        f"rc={p.returncode} summary={(s1 or {}).get('copied_l2r')}"))
    checks.append(check("keep.txt" in before and before["keep.txt"]["method"] == zipfile.ZIP_DEFLATED
                        and before["keep.txt"]["csize"] < before["keep.txt"]["size"],
                        "测试前提：keep.txt 以 Deflate 压缩且压缩后更小（重压缩可被字节级检出）",
                        f"info={ {k:before['keep.txt'][k] for k in ('method','size','csize')} if 'keep.txt' in before else None }"))

    # modify one local file (in-place edit, as a normal user editor would)
    make_file(left, "modify.txt", b"NEW-CONTENT-" * 500, time.time())
    p_diag, cmp_diag = compare_cli(left, z)
    rd = row_map(cmp_diag)
    checks.append(check((rd.get("modify.txt") or {}).get("category") != "equal",
                        "原地修改本地文件（大小/内容/mtime 改变，父目录 mtime 不变）后 compare 立即检出变更（本地索引缓存失效）",
                        f"row={ {k:(rd.get('modify.txt') or {}).get(k) for k in ('category','action','left_size','right_size')} } "
                        f"index_cache_exists={(left/'.sync_zip_rust'/'index.json').exists()}"))
    invalidate_local_cache(left)  # workaround so the rest of the sync chain can be verified
    p, s2 = sync_cli(left, z, "mirror")
    after = zip_infos(z)
    c_mod = zipfile.crc32(b"NEW-CONTENT-" * 500) & 0xffffffff
    checks.append(check(p.returncode == 0 and s2 and s2["copied_l2r"] == 1 and "modify.txt" in after
                        and after["modify.txt"]["crc"] == c_mod and after["modify.txt"]["size"] == 6000,
                        "修改 modify.txt 后 mirror 同步：仅该条目被更新（copied_l2r=1，CRC/大小为新内容）",
                        f"rc={p.returncode} summary={json.dumps(s2, ensure_ascii=False) if s2 else p.stderr[:200]} "
                        f"entry_crc={after.get('modify.txt',{}).get('crc',0):08x} expect={c_mod:08x}"))

    same = []
    diff = []
    for name in ("keep.txt", "other.txt", "delme.txt"):
        b, a = before.get(name), after.get(name)
        if b and a and b["raw"] == a["raw"] and b["crc"] == a["crc"] and b["csize"] == a["csize"] and b["date_time"] == a["date_time"]:
            same.append(name)
        else:
            diff.append(name)
    checks.append(check(not diff and len(same) == 3,
                        "未变更条目保持原始压缩数据（raw compressed bytes / CRC / csize / date_time 全等）",
                        f"identical={same} changed={diff} "
                        f"keep raw len={len(after.get('keep.txt',{}).get('raw',b''))}"))

    (left / "delme.txt").unlink()
    p, s3 = sync_cli(left, z, "mirror")
    after2 = zip_infos(z)
    checks.append(check(p.returncode == 0 and s3 and s3["deleted_right"] == 1 and "delme.txt" not in after2,
                        "本地删除 delme.txt 后 mirror 同步：zip 条目被删除",
                        f"rc={p.returncode} deleted_right={(s3 or {}).get('deleted_right')} zip_names={sorted(after2)}"))
    p, cmp1 = compare_cli(left, z)
    s = cmp1["summary"] if cmp1 else None
    checks.append(check(p.returncode == 0 and s and s["equal"] == s["total"] and s["total"] == 3,
                        "同步后 compare 全部 Equal",
                        f"summary={s}"))
    return {"id": "T2", "title": "PRD §7.2 修改/删除镜像同步 + 未变更条目 raw-copy", "prd": "§7.2",
            "checks": checks, "dir": str(d)}

# ============================================================
# T3  PRD §7.3  two-way: zip->local add/modify/delete; conflict detected, not overwritten
# ============================================================
def test_t3():
    d = WORK / "t3"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t0 = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "base.txt", b"base" * 50, t0)
    make_file(left, "upd.txt", b"upd-v1" * 50, t0)
    make_file(left, "del.txt", b"del-v1" * 50, t0)
    make_file(left, "conflict.txt", b"conflict-base" * 50, t0)
    create_zip(z, {})
    checks = []
    p, s0 = sync_cli(left, z, "two_way")
    checks.append(check(p.returncode == 0 and s0 is not None,
                        "双向模式基线同步（首次）",
                        f"rc={p.returncode} summary={json.dumps(s0, ensure_ascii=False) if s0 else p.stderr[:200]}"))

    # mutate zip side: add, modify, delete; and modify conflict.txt on zip
    right_dt = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(time.time() + 20))
    def mut(e):
        del e["del.txt"]
        e["upd.txt"] = {"data": b"upd-from-zip-v2" * 60, "dt": time.localtime(time.time() + 20)[:6]}
        e["conflict.txt"] = {"data": b"conflict-RIGHT" * 50, "dt": time.localtime(time.time() + 20)[:6]}
        e["new_from_zip.txt"] = {"data": b"new-file-from-zip" * 40, "dt": time.localtime(time.time() + 20)[:6]}
    rewrite_zip(z, mut)

    # modify conflict.txt locally too (later, so both sides changed since base)
    make_file(left, "conflict.txt", b"conflict-LEFT" * 50, time.time() + 40)

    p, cmp1 = compare_cli(left, z)
    rm = row_map(cmp1)
    def act(name): return (rm.get(name) or {}).get("action"), (rm.get(name) or {}).get("category")
    checks.append(check(cmp1 and cmp1["summary"]["only_right"] >= 1 and act("new_from_zip.txt")[0] == "copy_r2_l",
                        "compare 识别 zip 新增 new_from_zip.txt → action=copy_r2_l",
                        f"row={rm.get('new_from_zip.txt')}"))
    checks.append(check(act("upd.txt")[0] == "copy_r2_l" and act("upd.txt")[1] in ("right_newer",),
                        "compare 识别 zip 修改 upd.txt → right_newer/copy_r2_l",
                        f"row={ {k:rm.get('upd.txt',{}).get(k) for k in ('category','action','note')} }"))
    checks.append(check(act("del.txt")[0] == "delete_left",
                        "compare 识别 zip 删除 del.txt → action=delete_left",
                        f"row={ {k:rm.get('del.txt',{}).get(k) for k in ('category','action','note')} }"))
    checks.append(check(act("conflict.txt")[0] == "conflict" and act("conflict.txt")[1] == "conflict"
                        and cmp1["summary"]["conflict"] >= 1,
                        "两侧同时修改同一文件 → Conflict / action=conflict",
                        f"row={ {k:rm.get('conflict.txt',{}).get(k) for k in ('category','action','note')} } summary={cmp1 and cmp1['summary']}"))

    # QA workaround: invalidate local index cache so the locally-edited conflict.txt is re-scanned
    invalidate_local_cache(left)
    p, cmpc = compare_cli(left, z)
    rmc = row_map(cmpc)
    checks.append(check(cmpc and (rmc.get("conflict.txt") or {}).get("category") == "conflict"
                        and (rmc.get("conflict.txt") or {}).get("action") == "conflict",
                        "缓存失效后 compare：两侧同时修改 conflict.txt → Conflict / action=conflict",
                        f"row={ {k:(rmc.get('conflict.txt') or {}).get(k) for k in ('category','action','note')} } summary={cmpc and cmpc['summary']}"))
    p, s2 = sync_cli(left, z, "two_way")
    lf = local_files(left); zi = zip_infos(z)
    checks.append(check((left / "new_from_zip.txt").exists() and lf.get("new_from_zip.txt") == b"new-file-from-zip" * 40,
                        "双向同步：zip 新增文件反向同步到本地",
                        f"exists={(left/'new_from_zip.txt').exists()} content_ok={lf.get('new_from_zip.txt') == b'new-file-from-zip'*40}"))
    checks.append(check(lf.get("upd.txt") == b"upd-from-zip-v2" * 60,
                        "双向同步：zip 修改的文件反向更新本地 upd.txt",
                        f"local_size={len(lf.get('upd.txt', b''))}"))
    checks.append(check(not (left / "del.txt").exists(),
                        "双向同步：zip 删除传播到本地（del.txt 被删）",
                        f"left_exists={(left/'del.txt').exists()} summary={json.dumps({k:(s2 or {}).get(k) for k in ('copied_r2l','deleted_left','conflicts_skipped')}, ensure_ascii=False)}"))
    checks.append(check(lf.get("conflict.txt") == b"conflict-LEFT" * 50
                        and zi.get("conflict.txt", {}).get("crc") == (zipfile.crc32(b"conflict-RIGHT" * 50) & 0xffffffff)
                        and (s2 or {}).get("conflicts_skipped", 0) >= 1,
                        "冲突默认不覆盖：本地保留 LEFT、zip 保留 RIGHT，摘要 conflicts_skipped>=1 并列出",
                        f"local_is_LEFT={lf.get('conflict.txt') == b'conflict-LEFT'*50} "
                        f"zip_is_RIGHT={zi.get('conflict.txt',{}).get('crc') == (zipfile.crc32(b'conflict-RIGHT'*50) & 0xffffffff)} "
                        f"summary={ {k:(s2 or {}).get(k) for k in ('conflicts_skipped','notes')} }"))
    p, cmp2 = compare_cli(left, z)
    checks.append(check(cmp2 and (row_map(cmp2).get("conflict.txt") or {}).get("category") == "conflict",
                        "同步后冲突仍未解决，compare 仍报 conflict",
                        f"summary={cmp2 and cmp2['summary']}"))
    return {"id": "T3", "title": "PRD §7.3 双向同步（反向增/改/删）+ 冲突默认不覆盖", "prd": "§7.3",
            "checks": checks, "dir": str(d)}

# ============================================================
# T4  PRD §7.4  update mode does not delete extra right-side entries
# ============================================================
def test_t4():
    d = WORK / "t4"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t0 = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "a.txt", b"aaa" * 100, t0)
    make_file(left, "b.txt", b"bbb-v1" * 100, t0)
    create_zip(z, {})
    checks = []
    p, s0 = sync_cli(left, z, "mirror")
    # add a right-only entry externally and modify b.txt locally
    def mut(e):
        e["right_extra.txt"] = {"data": b"only-in-zip" * 30, "dt": time.localtime()[0:6]}
    rewrite_zip(z, mut)
    before = zip_infos(z)   # snapshot AFTER external zip rewrite, BEFORE sync (QA fixture fix)
    make_file(left, "b.txt", b"bbb-v2-updated" * 120, time.time())
    invalidate_local_cache(left)
    p, s1 = sync_cli(left, z, "update")
    after = zip_infos(z)
    checks.append(check(p.returncode == 0 and s1 and s1["deleted_right"] == 0 and "right_extra.txt" in after
                        and after.get("right_extra.txt", {}).get("crc") == (zipfile.crc32(b"only-in-zip" * 30) & 0xffffffff),
                        "update 模式：zip 右侧多余条目 right_extra.txt 保留且内容完整，deleted_right=0",
                        f"rc={p.returncode} summary={json.dumps(s1, ensure_ascii=False) if s1 else p.stderr[:200]} "
                        f"zip_names={sorted(after)}"))
    checks.append(check(after.get("b.txt", {}).get("crc") == (zipfile.crc32(b"bbb-v2-updated" * 120) & 0xffffffff),
                        "update 模式：左侧更新的 b.txt 写入 zip",
                        f"b_crc={after.get('b.txt',{}).get('crc',0):08x} expect={zipfile.crc32(b'bbb-v2-updated'*120) & 0xffffffff:08x}"))
    checks.append(check(before.get("a.txt", {}).get("raw") == after.get("a.txt", {}).get("raw"),
                        "update 模式：未变更 a.txt 保持原始压缩字节",
                        f"raw_equal={before.get('a.txt',{}).get('raw') == after.get('a.txt',{}).get('raw')}"))
    la = local_files(left)
    obs = f"left_after={sorted(la.keys())}"
    checks.append(check("right_extra.txt" not in la,
                        "update 模式（PRD §4.1：只把左侧新增/更新写入 zip；不删除 zip 多余）不应把 zip 多余条目拉到本地",
                        f"left_after={sorted(la.keys())} summary={json.dumps(s1, ensure_ascii=False) if s1 else None}"))
    return {"id": "T4", "title": "PRD §7.4 更新模式不删除 zip 右侧多余条目", "prd": "§7.4",
            "checks": checks, "dir": str(d), "obs": obs}

# ============================================================
# T5  PRD §7.5  content comparison using central-directory CRC
# ============================================================
def test_t5():
    d = WORK / "t5"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    dt = (2024, 7, 1, 12, 0, 0)
    t = time.mktime(dt + (0, 0, -1))
    same_diff_left = b"A" * 1000
    same_diff_right = b"B" * 1000
    same_both = b"S" * 800
    make_file(left, "same_size_diff.bin", same_diff_left, t)
    make_file(left, "same_size_same.bin", same_both, t)
    create_zip(z, {
        "same_size_diff.bin": (same_diff_right, dt),
        "same_size_same.bin": (same_both, dt),
    })
    checks = []
    p_ts, c_ts = compare_cli(left, z)
    rm_ts = row_map(c_ts)
    checks.append(check(c_ts and rm_ts.get("same_size_diff.bin", {}).get("category") == "equal" and
                        rm_ts.get("same_size_same.bin", {}).get("category") == "equal",
                        "time+size 比较：同大小同时间（内容不同）被判 Equal（对照组）",
                        f"rc={p_ts.returncode} summary={c_ts and c_ts['summary']}"))
    p_c, c_c = compare_cli(left, z, ("--compare-variant", "content"))
    rm_c = row_map(c_c)
    row_diff = rm_c.get("same_size_diff.bin", {})
    row_same = rm_c.get("same_size_same.bin", {})
    checks.append(check(p_c.returncode == 1 and row_diff.get("category") not in (None, "equal"),
                        "按内容比较：大小相同但内容不同被识别为不同（非 Equal）",
                        f"rc={p_c.returncode} row={ {k:row_diff.get(k) for k in ('category','action','note','right_crc','left_size','right_size')} }"))
    checks.append(check(row_diff.get("right_crc") == (zipfile.crc32(same_diff_right) & 0xffffffff),
                        "zip 侧使用中央目录 CRC（right_crc == zip 条目 CRC）",
                        f"right_crc={row_diff.get('right_crc')} zip_crc={zipfile.crc32(same_diff_right) & 0xffffffff:08x}"))
    checks.append(check(row_same.get("category") == "equal",
                        "按内容比较：内容相同（同大小同时间）判 Equal",
                        f"row={ {k:row_same.get(k) for k in ('category','action','right_crc')} }"))
    checks.append(check(c_c and c_c["summary"]["equal"] == 1 and c_c["summary"]["total"] == 2,
                        "内容比较 summary：equal=1, total=2",
                        f"summary={c_c and c_c['summary']}"))
    return {"id": "T5", "title": "PRD §7.5 按内容比较（中央目录 CRC）", "prd": "§7.5",
            "checks": checks, "dir": str(d)}

# ============================================================
# T6  PRD §7.6  filters: *.tmp excluded, \SubFolder\ excludes whole subtree
# ============================================================
def test_t6():
    d = WORK / "t6"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "keep.txt", b"keep", t)
    make_file(left, "skip.tmp", b"tmp-root", t)
    make_file(left, "docs/note.txt", b"note", t)
    make_file(left, "docs/scratch.tmp", b"tmp-docs", t)
    make_file(left, "SubFolder/in_sub.txt", b"in-sub", t)
    make_file(left, "SubFolder/deep/deep.txt", b"deep", t)
    create_zip(z, {})
    checks = []
    settings = default_settings(sync_variant="mirror",
                                filter={"include": [], "exclude": ["*.tmp", "\\SubFolder\\"]})
    with Server() as srv:
        st, cmp = srv.post("/api/compare", {"left": str(left), "right": str(z), "settings": settings})
        rows = cmp.get("rows", []) if isinstance(cmp, dict) else []
        names = sorted(r["path"] for r in rows if not r.get("is_dir"))
        checks.append(check(st == 200 and "skip.tmp" not in names and "docs/scratch.tmp" not in names,
                            "过滤 *.tmp：根目录与子目录的 .tmp 均不出现在 compare 结果",
                            f"http={st} rows={names}"))
        checks.append(check(st == 200 and not any(n.startswith("SubFolder/") or n == "SubFolder" for n in names),
                            "过滤 \\SubFolder\\：整个目录及子目录文件被排除（不在 compare 结果）",
                            f"rows={names} sub_rows={[n for n in names if n.startswith('SubFolder')]}"))
        checks.append(check(st == 200 and "keep.txt" in names and "docs/note.txt" in names,
                            "过滤后正常文件 keep.txt / docs/note.txt 仍保留",
                            f"rows={names}"))
        st2, summ = srv.post("/api/sync", {"left": str(left), "right": str(z), "settings": settings})
        zi = zip_infos(z) if z.exists() else {}
        znames = sorted(zi.keys())
        checks.append(check(st2 == 200 and not any(n.endswith(".tmp") for n in znames),
                            "过滤 *.tmp：同步后 zip 中无 .tmp 条目",
                            f"http={st2} zip={znames} summary={summ if st2 != 200 else {k:summ.get(k) for k in ('copied_l2r',)}}"))
        checks.append(check(st2 == 200 and not any(n.startswith("SubFolder/") for n in znames),
                            "过滤 \\SubFolder\\：同步后 zip 中无 SubFolder 子树条目",
                            f"zip={znames}"))
    return {"id": "T6", "title": "PRD §7.6 过滤器：*.tmp 与 \\SubFolder\\（经 HTTP API，CLI 无 filter 参数）", "prd": "§7.6",
            "checks": checks, "dir": str(d)}

# ============================================================
# T7  PRD §7.7  versioning: overwritten/deleted files go to version folder, timestamp_file naming
# ============================================================
def test_t7():
    d = WORK / "t7"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t0 = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "v.txt", b"v1-local" * 20, t0)
    make_file(left, "m.txt", b"m1-local" * 20, t0)
    make_file(left, "gone.txt", b"gone-local" * 20, t0)
    create_zip(z, {})
    checks = []
    p, s0 = sync_cli(left, z, "two_way")
    checks.append(check(p.returncode == 0 and s0 is not None, "双向基线同步完成",
                        f"rc={p.returncode} run_id={(s0 or {}).get('run_id')}"))

    # (A) right side modifies v.txt -> sync with --versioning : local overwrite
    def mut(e):
        del e["gone.txt"]
        e["v.txt"] = {"data": b"v2-from-zip" * 30, "dt": time.localtime(time.time() + 20)[:6]}
    rewrite_zip(z, mut)
    p, s1 = sync_cli(left, z, "two_way", versioning=True)
    vdir = left / ".sync_zip_rust_versions"
    ver_files = sorted(str(x.relative_to(left)).replace("\\", "/") for x in vdir.rglob("*") if x.is_file()) if vdir.exists() else []
    checks.append(check(vdir.exists() and len(ver_files) >= 1,
                        "带 --versioning 同步后存在版本文件夹并保存了被覆盖/删除的文件",
                        f"rc={p.returncode} summary_versioned={(s1 or {}).get('versioned')} version_files={ver_files} "
                        f"notes={(s1 or {}).get('notes')}"))
    # which content was versioned for v.txt
    v_saved = [x for x in (vdir.rglob("*") if vdir.exists() else []) if x.is_file() and x.name.startswith("v.")]
    contents = {str(x.relative_to(left)).replace("\\", "/"): x.read_bytes()[:40] for x in v_saved}
    checks.append(check(any(x.read_bytes() == b"v1-local" * 20 for x in v_saved),
                        "覆盖前旧版本（本地 v1-local）被存入版本文件夹",
                        f"v_saved={contents} local_now={(left/'v.txt').read_bytes()[:30]}"))
    naming_ok = any(re.search(r"\d{8}[_\-]?\d{6}", x.name) for x in (vdir.rglob("*") if vdir.exists() else []) if x.is_file())
    checks.append(check(naming_ok,
                        "版本文件命名符合 timestamp_file 规则（文件名含时间戳）",
                        f"version_files={ver_files}"))
    # (B) left modifies m.txt -> mirror overwrite zip side with --versioning
    make_file(left, "m.txt", b"m2-local" * 30, time.time() + 5)
    invalidate_local_cache(left)
    p, s2 = sync_cli(left, z, "mirror", versioning=True)
    ver_files2 = sorted(str(x.relative_to(left)).replace("\\", "/") for x in vdir.rglob("*") if x.is_file()) if vdir.exists() else []
    zi = zip_infos(z)
    old_saved = any((x.read_bytes() == b"m1-local" * 20) for x in (vdir.rglob("*") if vdir.exists() else []) if x.is_file())
    checks.append(check(old_saved,
                        "覆盖 zip 条目的旧版本（m1-local）进入版本文件夹",
                        f"summary={(s2 or {}).get('versioned')} version_files={ver_files2} zip_m_crc_ok={zi.get('m.txt',{}).get('crc') == (zipfile.crc32(b'm2-local'*30) & 0xffffffff)}"))
    return {"id": "T7", "title": "PRD §7.7 版本管理：覆盖/删除文件进版本文件夹 + timestamp_file 命名", "prd": "§7.7",
            "checks": checks, "dir": str(d)}

# ============================================================
# T8  PRD §4.1/§7.2  move/rename: detected via database, raw-copied without recompression
# ============================================================
def test_t8():
    d = WORK / "t8"; left = d / "left"; z = d / "repo.zip"
    left.mkdir(parents=True)
    t0 = time.mktime((2024, 5, 6, 12, 0, 0, 0, 0, -1))
    make_file(left, "docs/report.txt", b"REPORT-LINE-" * 2500, t0)
    make_file(left, "docs/other.txt", b"other" * 100, t0)
    create_zip(z, {})
    checks = []
    p, s0 = sync_cli(left, z, "two_way")
    before = zip_infos(z)
    checks.append(check(p.returncode == 0 and "docs/report.txt" in before
                        and before["docs/report.txt"]["csize"] < before["docs/report.txt"]["size"],
                        "基线双向同步完成，report.txt 以 Deflate 存储（csize<size）",
                        f"rc={p.returncode} info={ {k:before.get('docs/report.txt',{}).get(k) for k in ('size','csize','method')} }"))
    # rename + move locally
    new_rel = "archive/2026/report_final.txt"
    dst = left / new_rel
    dst.parent.mkdir(parents=True, exist_ok=True)
    os.rename(left / "docs/report.txt", dst)
    p_c, cmp1 = compare_cli(left, z)
    rm = row_map(cmp1)
    old_row = rm.get("docs/report.txt", {})
    checks.append(check(cmp1 and old_row.get("category") == "moved_left_to_right"
                        and old_row.get("action") == "rename_l2_r" and old_row.get("move_to") == new_rel,
                        "compare 识别本地移动/重命名：moved_left_to_right / rename_l2_r / move_to 正确",
                        f"rc={p_c.returncode} old_row={ {k:old_row.get(k) for k in ('category','action','move_to','note')} } summary={cmp1 and cmp1['summary']}"))
    p, s1 = sync_cli(left, z, "two_way")
    after = zip_infos(z)
    raw_same = after.get(new_rel, {}).get("raw") == before.get("docs/report.txt", {}).get("raw")
    meta_same = (after.get(new_rel, {}).get("csize") == before.get("docs/report.txt", {}).get("csize")
                 and after.get(new_rel, {}).get("crc") == before.get("docs/report.txt", {}).get("crc")
                 and after.get(new_rel, {}).get("date_time") == before.get("docs/report.txt", {}).get("date_time"))
    checks.append(check(p.returncode == 0 and (s1 or {}).get("renamed") == 1 and "docs/report.txt" not in after and new_rel in after,
                        "同步后 zip 仅含新路径（旧路径移除），summary.renamed=1",
                        f"rc={p.returncode} renamed={(s1 or {}).get('renamed')} zip_names={sorted(after)} bytes_written={(s1 or {}).get('bytes_written')}"))
    checks.append(check(raw_same and meta_same,
                        "重命名条目为原始压缩数据 raw-copy（压缩字节 / csize / CRC / date_time 完全一致，未重压缩）",
                        f"raw_bytes_identical={raw_same} meta_identical={meta_same} "
                        f"csize_before={before.get('docs/report.txt',{}).get('csize')} csize_after={after.get(new_rel,{}).get('csize')} "
                        f"bytes_written={(s1 or {}).get('bytes_written')}"))
    state_path = Path(str(z) + ".szr_state.json")
    ops_ok = False; ops_ev = "state not found"
    if state_path.exists():
        st = json.loads(state_path.read_text(encoding="utf-8"))
        hist = st.get("history", [])
        ops = hist[-1].get("ops", []) if hist else []
        ren = [o for o in ops if o.get("action") == "rename_zip"]
        ops_ok = bool(ren) and "raw copy" in (ren[0].get("note") or "")
        ops_ev = f"ops={ops}"
    checks.append(check(ops_ok, "状态库 history 记录 rename_zip（note 含 raw copy）", ops_ev))
    return {"id": "T8", "title": "PRD §4.1/§7.2 移动/重命名检测且不重新压缩（raw copy）", "prd": "§4.1/§7.2",
            "checks": checks, "dir": str(d)}


DEFECTS = """
### 真实产品缺陷（均有本报告 FAIL 行与工具证据；非夹具问题）

1. **D1 本地索引缓存不随文件原地修改失效（高）** — `src/index.rs:76 signature_of` 只汇总目录 mtime+目录数，`load_or_scan_hit` 命中缓存即跳过扫描。原地修改文件（大小/内容/mtime 变，父目录 mtime 不变）后 compare 返回 `equal`（T2 FAIL 行：left_size/right_size 仍报旧值），若开启该缓存（本测试中 .sync_zip_rust/index.json 命中），后续 sync 亦不写入（对照探测 _probe：仅改动文件、父目录 mtime 不变时 compare 仍 equal，touch 父目录后才检出 left_newer）。影响 PRD §7.2 核心路径；日常编辑器保存即为原地改写。
2. **D2 过滤器 `\\SubFolder\\` 不生效（中）** — `src/filter.rs:33 pattern_matches` 把 `\\` 换成 `/` 后得 `/SubFolder/`，按 anchored 规则要求 rel 以 `/SubFolder/` 结尾，无法匹配相对路径 `SubFolder/in_sub.txt`。PRD §7.6 与 §4.3 明确示例 `\\SubFolder\\`。实测 `SubFolder`、`SubFolder/**` 可用，唯独 PRD 字面写法失效（T6 两条 FAIL）。
3. **D3 版本管理内容错位：被覆盖的本地旧版本丢失（高）** — `src/sync.rs:138-147` 在做 zip→本地覆盖时，写入版本目录的是 **zip 侧将被写入的新内容**（v2-from-zip），而 PRD §4.5 要求"被删除/覆盖的文件保存到版本文件夹"（应为本地被覆盖前的 v1-local）。T7 FAIL 行：版本文件内容 == 覆盖后的本地内容。另：被本地新内容覆盖的 zip 侧旧版本（m1-local）完全没有进入版本文件夹（T7 第 5 条 FAIL，sync.rs 仅在 to_local 分支写版本）。
4. **D4 版本命名不符合 `timestamp_file` 规则（中）** — `src/state.rs:148 version_dir` 固定为 `.sync_zip_rust_versions/run-0002/<原名>`，无时间戳；PRD §7.7 / §11 配置要求 `naming: timestamp_file`。T7 FAIL 行 `version_files=[...run-0002/v.txt]`。
5. **D5 Sync 后冲突未保持 Conflict / base 被旧缓存污染（中）** — `src/sync.rs:299-320` 更新 base 时用 `load_or_scan_hit`（可能命中过期缓存），且 conflict 跳过项的 base 沿用旧值。T3：conflict.txt 跳过未覆盖（符合预期）但下一轮 compare 变为 `right_newer`（不再是 conflict），PRD §7.3 要求"被识别为 Conflict，默认不覆盖且摘要列出"。
6. **D6 Update 模式把 zip 侧多余条目拉回本地（中）** — PRD §4.1：Update 只把"左侧新增/更新的文件写入右侧 zip；不删除 zip 中多余条目"，不应产生 zip→本地复制。实测 update 模式 `copied_r2l=1`，`right_extra.txt` 被拉入 left（T4 FAIL 行）。（最终修订夹具后 a.txt raw 检查为 raw_equal=True PASS，但目录被拉入本地的行为仍违反 Update 语义。）

### 测试夹具/脚本自纠（非产品缺陷，已在最终版本修正）
- T1 断言 `created_zip=true` 过严：空 zip 由夹具预先创建，应为 `zip_rebuilt=true`（已改）。
- T3/T8 断言动作枚举字符串写成 `copy_r2l/rename_l2r`，实际序列化为 `copy_r2_l/rename_l2_r`（已改）。
- T4 在 rewrite_zip（Python 重压缩整包）之前取 raw 快照，导致"未变更条目 raw 不变"被夹具误报（已改：改为重写后、同步前快照）。
- T7 第二个场景未实际修改 m.txt 即断言 m2-local 进 zip（已补写文件）。

### 验收结论
- 组通过率见上方汇总（最终运行后重新生成）。PASS 的核心项：T1 镜像首同步（条目集合/CRC/mtime/再次 compare 全 Equal）、T5 内容比较（CRC 中央目录）、T8 移动重命名 raw-copy、T2 删除传播与未变更 raw 保真、T3 双向反向增改删与冲突默认不覆盖、T6 *.tmp 过滤、T7 版本文件夹存在性。
- 阻塞 PRD §7 验收的缺陷：D1（§7.2）、D3/D4（§7.7）、D2（§7.6）、D6（§7.4 语义）。
"""

def main():
    WORK.mkdir(parents=True, exist_ok=True)
    tests = [test_t1, test_t2, test_t3, test_t4, test_t5, test_t6, test_t7, test_t8]
    for fn in tests:
        try:
            r = fn()
        except Exception as e:
            r = {"id": fn.__name__.upper(), "title": fn.__name__, "prd": "",
                 "checks": [(False, "测试执行异常", traceback.format_exc())], "dir": ""}
        RESULTS.append(r)

    lines = []
    total_checks = sum(len(r["checks"]) for r in RESULTS)
    passed_checks = sum(1 for r in RESULTS for c in r["checks"] if c[0])
    pass_tests = sum(1 for r in RESULTS if all(c[0] for c in r["checks"]))
    lines.append("# sync_zip_rust 端到端验收报告（QA）\n")
    lines.append(f"- 日期：{time.strftime('%Y-%m-%d %H:%M:%S')}")
    lines.append(f"- 被测程序：`{EXE}`（文件 mtime {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(EXE.stat().st_mtime))}，{EXE.stat().st_size} bytes）")
    lines.append(f"- 测试脚本：`{Path(__file__).resolve()}`")
    lines.append(f"- 临时工作目录（全部夹具仅在此）：`{WORK}`")
    lines.append("- 未触碰 `D:\\00synchronize\\minus`、`G:`；未修改被测仓库任何源码/数据。")
    lines.append(f"- 总计：测试组 {pass_tests}/{len(RESULTS)} 通过；断言 {passed_checks}/{total_checks} 通过。\n")
    lines.append("## 汇总\n")
    lines.append("| 用例 | 验收项 | PRD | 结果 | 通过/总数 |")
    lines.append("|---|---|---|---|---|")
    for r in RESULTS:
        ok_n = sum(1 for c in r["checks"] if c[0]); tot = len(r["checks"])
        verdict = "PASS" if ok_n == tot else "FAIL"
        lines.append(f"| {r['id']} | {esc(r['title'])} | {esc(r['prd'])} | {verdict} | {ok_n}/{tot} |")
    lines.append("")
    for r in RESULTS:
        ok_n = sum(1 for c in r["checks"] if c[0]); tot = len(r["checks"])
        verdict = "PASS" if ok_n == tot else "FAIL"
        lines.append(f"## {r['id']} [{verdict}] {r['title']}\n")
        lines.append(f"- 夹具目录：`{r.get('dir','')}`")
        if r.get("obs"):
            lines.append(f"- 观察：{esc(r['obs'])}")
        lines.append("")
        lines.append("| 状态 | 断言 | 证据 |")
        lines.append("|---|---|---|")
        for ok, desc, ev in r["checks"]:
            lines.append(f"| {'PASS' if ok else 'FAIL'} | {esc(desc)} | `{esc(ev)[:1800]}` |")
        lines.append("")
    lines.append("## 缺陷与结论（QA 汇总）\n")
    lines.append(DEFECTS)
    lines.append("")
    REPORT.write_text("\n".join(lines), encoding="utf-8")
    print(f"REPORT={REPORT}")
    print(f"SUMMARY tests_pass={pass_tests}/{len(RESULTS)} checks_pass={passed_checks}/{total_checks}")
    for r in RESULTS:
        fails = [c[1] for c in r["checks"] if not c[0]]
        print(r["id"], "PASS" if not fails else "FAIL", ("FAILED: " + " ; ".join(fails)) if fails else "")
    return 0

if __name__ == "__main__":
    sys.exit(main())
