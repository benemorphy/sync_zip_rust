//! Sync engine: rebuild zip (raw_copy for untouched/moved entries), extract to local, update state.

use crate::compare::compare;
use crate::index::{join_rel, normalize_rel, win_long};
use crate::model::*;
use crate::progress;
use crate::state::{self, BaseEntry, RunOp, RunRecord, ZipIdentity};
use crate::timeutil;
use crate::zipfs::{read_zip_index, ZipIndex};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};


/// 冲突保留双方时 zip 侧副本的相对路径：name.conflict-<ts>.ext
fn conflict_copy_rel(rel: &str, ts: i64) -> String {
    match rel.rfind('.') {
        Some(i) if i > rel.rfind('/').map(|x| x as isize).unwrap_or(-1) as usize => format!("{}.conflict-{}{}", &rel[..i], ts, &rel[i..]),
        _ => format!("{}.conflict-{}", rel, ts),
    }
}

fn zip_datetime(unix: i64) -> DateTime {
    let (y, mo, d, h, mi, s) = timeutil::unix_to_local(unix);
    DateTime::from_date_and_time(y as u16, mo as u8, d as u8, h as u8, mi as u8, s as u8)
        .unwrap_or_else(|_| DateTime::default())
}

fn compressed_ext(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".gif", ".webp", ".mp4", ".mov", ".mkv", ".avi", ".zip", ".rar", ".7z",
     ".gz", ".xz", ".bz2", ".mp3", ".flac", ".aac", ".ogg", ".docx", ".xlsx", ".pptx", ".pdf"]
        .iter().any(|e| lower.ends_with(e))
}

fn method_for(rel: &str, s: &PairSettings, removable: bool) -> CompressionMethod {
    match s.zip.compression.as_str() {
        "store" => CompressionMethod::Stored,
        "deflate" => CompressionMethod::Deflated,
        _ => {
            if removable && s.zip.usb_optimize { CompressionMethod::Stored }
            else if compressed_ext(rel) { CompressionMethod::Stored }
            else { CompressionMethod::Deflated }
        }
    }
}

fn copy_file_to_local(from: &Path, to: &Path, mtime: i64) -> io::Result<()> {
    if let Some(dir) = to.parent() { fs::create_dir_all(dir)?; }
    let tmp = to.with_extension("szr_tmp");
    fs::copy(win_long(from), win_long(&tmp))?;
    if to.exists() {
        let _ = fs::remove_file(win_long(to));
    }
    fs::rename(win_long(&tmp), win_long(to))?;
    timeutil::set_mtime(to, mtime);
    Ok(())
}

/// Normalize the right-side zip path: trim quotes/spaces, auto-append `.zip` when missing,
/// and resolve relative paths against the current directory.
/// 使用用户输入的原始路径：只去掉首尾空白和引号，不自动改名、不补 .zip。
pub fn normalize_zip_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().trim().trim_matches('"').trim().to_string();
    PathBuf::from(s)
}

pub fn run_sync(left_dir: &Path, right_zip: &Path, s: &PairSettings) -> Result<SyncSummary, String> {
    progress::begin();
    // 单实例锁：同步期间在 <left>/.sync_zip_rust/sync.lock 写入 PID；存在且进程仍在则拒绝并发。
    let lock_dir = left_dir.join(".sync_zip_rust");
    let _ = fs::create_dir_all(&lock_dir);
    let lock_path = lock_dir.join("sync.lock");
    if let Ok(txt) = fs::read_to_string(&lock_path) {
        let pid: u32 = txt.trim().parse().unwrap_or(0);
        if pid > 0 && pid != std::process::id() && process_alive(pid) {
            progress::finish_err("另一个同步进程正在运行");
            return Err(format!("另一个同步进程正在运行（PID {}），已拒绝并发写入", pid));
        }
    }
    let _ = fs::write(&lock_path, std::process::id().to_string());
    let r = run_sync_inner(left_dir, right_zip, s);
    let _ = fs::remove_file(&lock_path);
    match &r {
        Ok(_) => progress::finish_ok(),
        Err(e) => progress::finish_err(e),
    }
    r
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn CloseHandle(h: isize) -> i32;
    }
    let h = unsafe { OpenProcess(0x1000, 0, pid) }; // PROCESS_QUERY_LIMITED_INFORMATION
    if h != 0 { unsafe { CloseHandle(h); } true } else { false }
}
#[cfg(not(windows))]
fn process_alive(_pid: u32) -> bool { false }

fn run_sync_inner(left_dir: &Path, right_zip: &Path, s: &PairSettings) -> Result<SyncSummary, String> {
    let t0 = std::time::Instant::now();
    // crash recovery: if a previous run died between renaming the old zip away and renaming the new one in,
    // restore the backup; also drop a stale temp zip from an aborted run.
    {
        let bak_old = std::path::PathBuf::from(format!("{}.szr_old", right_zip.to_string_lossy()));
        if !right_zip.exists() && bak_old.exists() {
            let _ = fs::rename(&bak_old, right_zip);
        }
        let tmp_old = std::path::PathBuf::from(format!("{}.szr_new", right_zip.to_string_lossy()));
        if tmp_old.exists() { let _ = fs::remove_file(&tmp_old); }
        if right_zip.exists() && bak_old.exists() { let _ = fs::remove_file(&bak_old); }
    }
    let right_zip = &normalize_zip_path(right_zip);
    progress::phase("比较文件夹与 ZIP", 1);
    let cmp = compare(left_dir, right_zip, s)?;
    progress::tick("比较完成");
    let mut ops: Vec<RunOp> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    let old_zip_exists = right_zip.exists();
    let old_size = fs::metadata(right_zip).map(|m| m.len()).unwrap_or(0);
    let zidx_old = if old_zip_exists { read_zip_index(right_zip)? } else {
        ZipIndex { zip_path: right_zip.to_string_lossy().to_string(), zip_size: 0, zip_mtime: 0, entries: BTreeMap::new(), dirs: vec![], has_mtime: true }
    };
    let removable = crate::usb::is_removable_path(right_zip);

    // ---- decide actions ----
    let mut to_zip: BTreeMap<String, bool> = BTreeMap::new();   // path => add from local as file
    let mut dirs_to_zip: Vec<String> = Vec::new();
    let mut zip_renames: BTreeMap<String, String> = BTreeMap::new(); // old path -> new path (raw copy with rename)
    let mut zip_drop: BTreeSet<String> = BTreeSet::new();
    let mut to_local: Vec<(String, i64)> = Vec::new();  // path from zip -> local
    let mut local_renames: Vec<(String, String)> = Vec::new();
    let mut local_delete: Vec<String> = Vec::new();
    let mut conflicts_skipped = 0usize;

    for row in cmp.rows.iter() {
        match row.action {
            Action::CopyL2R => { if !row.is_dir { to_zip.insert(row.path.clone(), true); } }
            Action::CopyR2L => { if !row.is_dir { to_local.push((row.path.clone(), row.right_mtime.unwrap_or(0))); } }
            Action::DeleteRight => { zip_drop.insert(row.path.clone()); }
            Action::DeleteLeft => { local_delete.push(row.path.clone()); }
            Action::RenameL2R => {
                if let Some(to) = &row.move_to {
                    zip_renames.insert(row.path.clone(), to.clone());
                }
            }
            Action::RenameR2L => {
                if let Some(to) = &row.move_to {
                    local_renames.push((row.path.clone(), to.clone()));
                    // zip already has the new name; drop the old entry
                    zip_drop.insert(row.path.clone());
                }
            }
            Action::MkDirRight => { dirs_to_zip.push(row.path.clone()); }
            Action::MkDirLeft => { let p = join_rel(left_dir, &row.path); let _ = fs::create_dir_all(p); }
            Action::Conflict => { conflicts_skipped += 1; }
            Action::None => {}
        }
    }
    // the move destination row also has action None; for local renames skip deleting the new path.
    let local_rename_targets: BTreeSet<String> = local_renames.iter().map(|(_, t)| t.clone()).collect();

    // ---- 1) extract zip -> local ----
    let mut copied_r2l = 0usize;
    let mut versioned = 0usize;
    let st_old = state::load(left_dir, right_zip);
    let run_id = st_old.as_ref().map(|x| x.run_counter).unwrap_or(0) + 1;

    progress::phase("解压 ZIP → 本地", to_local.len());
    if old_zip_exists && (!to_local.is_empty() || s.versioning) {
        let f = File::open(right_zip).map_err(|e| format!("打开 zip 失败: {}", e))?;
        let mut ar = ZipArchive::new(f).map_err(|e| format!("解析 zip 失败: {}", e))?;
        for (path, mtime) in to_local.iter() {
            let rel = normalize_rel(path);
            let target = join_rel(left_dir, &rel);
            if s.versioning && target.exists() {
                // 覆盖前把「旧本地文件」存入版本文件夹（timestamp_file 命名）
                let vp = state::version_ts_path(left_dir, run_id, &rel, timeutil::now_unix());
                if let Some(d) = vp.parent() { let _ = fs::create_dir_all(d); }
                if fs::copy(win_long(&target), win_long(&vp)).is_ok() {
                    versioned += 1;
                    notes.push(format!("版本已保留: {} -> {}", rel, vp.display()));
                }
            }
            let ze = match zidx_old.entries.get(&rel) { Some(z) => z.clone(), None => continue };
            let mut zf = ar.by_index(ze.index).map_err(|e| format!("读取 zip 条目 {} 失败: {}", rel, e))?;
            if let Some(d) = target.parent() { fs::create_dir_all(d).map_err(|e| format!("创建目录失败: {}", e))?; }
            let tmp = target.with_extension("szr_tmp");
            let mut out = File::create(win_long(&tmp)).map_err(|e| format!("写入失败: {}", e))?;
            io::copy(&mut zf, &mut out).map_err(|e| format!("解压失败 {}: {}", rel, e))?;
            drop(out);
            if target.exists() { let _ = fs::remove_file(win_long(&target)); }
            fs::rename(win_long(&tmp), win_long(&target)).map_err(|e| format!("重命名失败: {}", e))?;
            let mt = if ze.mtime > 0 { ze.mtime } else { *mtime };
            timeutil::set_mtime(&target, mt);
            copied_r2l += 1;
            progress::tick(&rel);
            ops.push(RunOp { action: "copy_r2l".into(), path: rel, from: None, ok: true, note: String::new() });
        }
    }

    // ---- 1.5) KeepBoth: 冲突时本地保留原文件，把 zip 侧内容另存为 name.conflict-<ts>.ext ----
    let mut kept_both = 0usize;
    if matches!(s.conflict_policy, ConflictPolicy::KeepBoth) && old_zip_exists {
        let ts = timeutil::now_unix();
        let keep: Vec<(String, i64)> = cmp.rows.iter()
            .filter(|r| r.category == Category::Conflict && r.action == Action::Conflict && !r.is_dir)
            .map(|r| (r.path.clone(), r.right_mtime.unwrap_or(0)))
            .collect();
        if !keep.is_empty() {
            let f = File::open(right_zip).map_err(|e| format!("打开 zip 失败: {}", e))?;
            let mut ar = ZipArchive::new(f).map_err(|e| format!("解析 zip 失败: {}", e))?;
            for (path, mtime) in keep {
                let rel = normalize_rel(&path);
                let ze = match zidx_old.entries.get(&rel) { Some(z) => z.clone(), None => continue };
                let alt = conflict_copy_rel(&rel, ts);
                let target = join_rel(left_dir, &alt);
                if let Some(d) = target.parent() { let _ = fs::create_dir_all(d); }
                let mut zf = ar.by_index(ze.index).map_err(|e| format!("读取 zip 条目 {} 失败: {}", rel, e))?;
                let mut out = File::create(win_long(&target)).map_err(|e| format!("写入失败: {}", e))?;
                io::copy(&mut zf, &mut out).map_err(|e| format!("解压失败 {}: {}", rel, e))?;
                drop(out);
                let mt = if ze.mtime > 0 { ze.mtime } else { mtime };
                timeutil::set_mtime(&target, mt);
                kept_both += 1;
                notes.push(format!("冲突保留双方: {} (本地保留原文件) -> {}", rel, alt));
                ops.push(RunOp { action: "keep_both".into(), path: alt, from: Some(rel), ok: true, note: "冲突保留双方（zip 侧副本文）".into() });
            }
        }
    }

    // ---- 2) local deletes / renames (with versioning) ----
    progress::phase("处理本地删除/重命名", local_delete.len() + local_renames.len());
    let mut deleted_left = 0usize;
    for rel in local_delete.iter() {
        if local_rename_targets.contains(rel) { continue; }
        let target = join_rel(left_dir, rel);
        if target.exists() {
            if s.versioning {
                let vp = state::version_ts_path(left_dir, run_id, rel, timeutil::now_unix());
                if let Some(d) = vp.parent() { let _ = fs::create_dir_all(d); }
                if fs::copy(win_long(&target), win_long(&vp)).is_ok() { versioned += 1; }
            }
            if fs::remove_file(win_long(&target)).is_ok() {
                deleted_left += 1;
                progress::tick(rel);
                ops.push(RunOp { action: "delete_left".into(), path: rel.clone(), from: None, ok: true, note: String::new() });
            }
        }
    }
    let mut renamed_local = 0usize;
    for (from, to) in local_renames.iter() {
        let f = join_rel(left_dir, from);
        let t = join_rel(left_dir, to);
        if f.exists() {
            if let Some(d) = t.parent() { let _ = fs::create_dir_all(d); }
            if fs::rename(win_long(&f), win_long(&t)).is_ok() {
                renamed_local += 1;
                progress::tick(to);
                ops.push(RunOp { action: "rename_local".into(), path: to.clone(), from: Some(from.clone()), ok: true, note: String::new() });
            }
        }
    }

    // ---- 2.5) versioning for zip-side overwritten/deleted entries ----
    if s.versioning && old_zip_exists && (!to_zip.is_empty() || !zip_drop.is_empty() || !zip_renames.is_empty()) {
        let mut vpaths: Vec<(String, usize)> = Vec::new();
        for rel in to_zip.keys() {
            if let Some(ze) = zidx_old.entries.get(rel) { if !ze.is_dir { vpaths.push((rel.clone(), ze.index)); } }
        }
        for rel in zip_drop.iter() {
            if let Some(ze) = zidx_old.entries.get(rel) { if !ze.is_dir { vpaths.push((rel.clone(), ze.index)); } }
        }
        if !vpaths.is_empty() {
            if let Ok(f) = File::open(right_zip) {
                if let Ok(mut ar) = ZipArchive::new(f) {
                    for (rel, idx) in vpaths {
                        if let Ok(mut zf) = ar.by_index(idx) {
                            let vp = state::version_ts_path(left_dir, run_id, &rel, timeutil::now_unix());
                            if let Some(d) = vp.parent() { let _ = fs::create_dir_all(d); }
                            let mut buf = Vec::new();
                            if std::io::copy(&mut zf, &mut buf).is_ok() && fs::write(win_long(&vp), &buf).is_ok() {
                                versioned += 1;
                                notes.push(format!("版本已保留(zip旧条目): {} -> {}", rel, vp.display()));
                            }
                        }
                    }
                }
            }
        }
    }

    // ---- 3) rebuild zip ----
    let mut copied_l2r = 0usize;
    let mut bytes_written = 0u64;
    let mut zip_rebuilt = false;
    let nr_zip = zip_renames.len() + zip_drop.len() + to_zip.len() + dirs_to_zip.len()
        + to_local.iter().filter(|(p, _)| !zidx_old.entries.contains_key(p)).count()
        + local_renames.iter().filter(|(f, _)| !zidx_old.entries.contains_key(f)).count();
    progress::phase("重建 ZIP（未变更条目原样拷贝）", if old_zip_exists { zidx_old.entries.len() } else { 0 } + to_zip.len());
    if nr_zip > 0 || !old_zip_exists {
        // entries that must not be copied unchanged
        let mut skip: BTreeSet<String> = BTreeSet::new();
        for p in zip_drop.iter() { skip.insert(p.clone()); }
        for p in to_zip.keys() { skip.insert(p.clone()); }
        for (old, _) in zip_renames.iter() { skip.insert(old.clone()); }
        for (from, _) in local_renames.iter() { skip.insert(from.clone()); }
        // renamed to an existing path? drop target too
        for (_, to) in zip_renames.iter() { skip.insert(to.clone()); }
        // local updated files replacing zip entries
        // (to_zip already in skip)

        let tmp_path = std::path::PathBuf::from(format!("{}.szr_new", right_zip.to_string_lossy()));
        if let Some(parent) = right_zip.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| format!("创建 ZIP 所在目录失败 {}: {}", parent.display(), e))?;
            }
        }
        {
            let out = File::create(&tmp_path).map_err(|e| format!("创建临时 zip 失败: {}", e))?;
            let mut zw = ZipWriter::new(out);
            if old_zip_exists {
                let f = File::open(right_zip).map_err(|e| format!("打开旧 zip 失败: {}", e))?;
                let mut ar = ZipArchive::new(f).map_err(|e| format!("解析旧 zip 失败: {}", e))?;
                for i in 0..ar.len() {
                    let zf = match ar.by_index_raw(i) { Ok(z) => z, Err(_) => continue };
                    let name = match zf.name() { Ok(n) => n.to_string(), Err(_) => continue };
                    let rel = normalize_rel(&name);
                    if rel.is_empty() { continue; }
                    if let Some(new_name) = zip_renames.get(&rel) {
                        zw.raw_copy_file_rename(zf, new_name.clone()).map_err(|e| format!("raw_copy_rename 失败 {}: {}", rel, e))?;
                        ops.push(RunOp { action: "rename_zip".into(), path: new_name.clone(), from: Some(rel.clone()), ok: true, note: "raw copy（未重压缩）".into() });
                    } else if skip.contains(&rel) {
                        progress::tick(&rel);
                        continue;
                    } else {
                        zw.raw_copy_file(zf).map_err(|e| format!("raw_copy 失败 {}: {}", rel, e))?;
                        progress::tick(&rel);
                    }
                }
            }
            // add files from local
            for rel in to_zip.keys() {
                let src = join_rel(left_dir, rel);
                let md = match fs::metadata(win_long(&src)) { Ok(m) => m, Err(_) => continue };
                let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
                let method = method_for(rel, s, removable);
                let mut opts = SimpleFileOptions::default().compression_method(method).last_modified_time(zip_datetime(mtime));
                if let Some(lv) = s.zip.level { opts = opts.compression_level(Some(lv as i64)); }
                zw.start_file(rel.clone(), opts).map_err(|e| format!("写入 zip 条目 {} 失败: {}", rel, e))?;
                let mut f = File::open(win_long(&src)).map_err(|e| format!("打开本地文件失败 {}: {}", rel, e))?;
                let n = io::copy(&mut f, &mut zw).map_err(|e| format!("压缩写入失败 {}: {}", rel, e))?;
                bytes_written += n;
                copied_l2r += 1;
                progress::add_bytes(n);
                progress::tick(&rel);
                ops.push(RunOp { action: "copy_l2r".into(), path: rel.clone(), from: None, ok: true, note: String::new() });
            }
            for d in dirs_to_zip.iter() {
                let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
                let _ = zw.add_directory(format!("{}/", d.trim_end_matches('/')), opts);
            }
            let zf_out = zw.finish().map_err(|e| format!("完成 zip 失败: {}", e))?;
            let _ = zf_out.sync_all();
        }
        // atomic replace
        if s.zip.write_zip_backup && old_zip_exists {
            let _ = fs::copy(right_zip, format!("{}.bak", right_zip.to_string_lossy()));
        }
        let bak_old = std::path::PathBuf::from(format!("{}.szr_old", right_zip.to_string_lossy()));
        if old_zip_exists {
            let _ = fs::remove_file(&bak_old);
            fs::rename(right_zip, &bak_old).map_err(|e| format!("替换 zip（备份旧文件）失败: {}", e))?;
        }
        match fs::rename(&tmp_path, right_zip) {
            Ok(_) => { let _ = fs::remove_file(&bak_old); zip_rebuilt = true; }
            Err(e) => {
                if old_zip_exists { let _ = fs::rename(&bak_old, right_zip); }
                return Err(format!("替换 zip 失败: {}", e));
            }
        }
    }

    // ---- 4) update state ----
    progress::phase("更新同步状态库", 1);
    let new_size = fs::metadata(right_zip).map(|m| m.len()).unwrap_or(0);
    let zidx_new = if right_zip.exists() { read_zip_index(right_zip)? } else {
        ZipIndex { zip_path: right_zip.to_string_lossy().to_string(), zip_size: 0, zip_mtime: 0, entries: BTreeMap::new(), dirs: vec![], has_mtime: true }
    };
    let (lidx_new, _) = crate::index::load_or_scan_hit(left_dir).map_err(|e| format!("扫描本地失败: {}", e))?;
    let mut st = state::load(left_dir, right_zip).unwrap_or_else(|| state::new_state(left_dir, right_zip));
    let conflict_paths: BTreeSet<String> = cmp.rows.iter()
        .filter(|r| r.category == Category::Conflict && r.action == Action::Conflict)
        .map(|r| r.path.clone()).collect();
    st.run_counter = run_id;
    st.zip_identity = ZipIdentity { size: new_size, mtime: zidx_new.zip_mtime, entry_count: zidx_new.entries.len() };
    let mut new_base: BTreeMap<String, BaseEntry> = BTreeMap::new();
    // base = what both sides agree on after sync: prefer local entry (exists) + zip crc
    for (path, ze) in zidx_new.entries.iter() {
        if ze.is_dir { continue; }
        if conflict_paths.contains(path) { continue; } // 冲突未解决：保留旧基线
        if let Some(le) = lidx_new.entries.get(path) {
            if le.is_dir { continue; }
            new_base.insert(path.clone(), BaseEntry { size: le.size, mtime: le.mtime, crc32: Some(ze.crc32),
                zip_crc: Some(ze.crc32), zip_csize: Some(ze.compressed_size), state: "file".into() });
        }
    }
    for (path, le) in lidx_new.entries.iter() {
        if le.is_dir { continue; }
        if !new_base.contains_key(path) {
            // left-only file / unresolved conflict: keep previous base entry if existed
            if let Some(b) = st.base.get(path) { new_base.insert(path.clone(), b.clone()); }
        }
    }
    st.base = new_base;
    st.last_sync = Some(state::LastSync { run_id, ts_unix: timeutil::now_unix(), ok: true, variant: format!("{:?}", s.sync_variant) });
    let summary = SyncSummary {
        run_id, copied_l2r, copied_r2l, deleted_left, deleted_right: zip_drop.len(), renamed: zip_renames.len() + renamed_local,
        conflicts_skipped, versioned, bytes_written, zip_rebuilt, created_zip: !old_zip_exists && new_size > 0,
        // kept_both 通过 notes/ops 记录
        zip_size_before: old_size, zip_size_after: new_size,
        elapsed_ms: t0.elapsed().as_millis(), notes: notes.clone(),
    };
    let _ = kept_both;
    if kept_both > 0 { notes.push(format!("冲突保留双方 {} 个", kept_both)); }
    st.history.push(RunRecord { run_id, started_unix: timeutil::now_unix(), finished_unix: timeutil::now_unix(),
        variant: format!("{:?}", s.sync_variant), compare_variant: format!("{:?}", s.compare_variant), ok: true,
        summary: serde_json::to_value(&summary).unwrap_or(serde_json::Value::Null), ops });
    if st.history.len() > 20 { let n = st.history.len() - 20; st.history.drain(0..n); }
    state::save(left_dir, right_zip, &st).map_err(|e| format!("保存状态库失败: {}", e))?;
    Ok(summary)
}
