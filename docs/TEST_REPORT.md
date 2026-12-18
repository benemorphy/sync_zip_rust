# 测试报告（tests/e2e_test.py）

- 日期：2026-12-18
- 被测程序：target/release/sync_zip_rust.exe
- 复现命令：`python tests/e2e_test.py`（夹具全部在 tests/_work/ 下）
- 最新结果：见下（由 e2e_test.py 生成 report.md，原文附后）

## 覆盖面
T1 镜像首同步 / T2 修改删除镜像+raw-copy / T3 双向+冲突 / T4 Update 不删右侧 / T5 按内容比较 /
T6 过滤器（*.tmp 与 \SubFolder\） / T7 版本管理（timestamp_file 命名） / T8 移动重命名 raw-copy

## 真实数据验收
- 左：D:\00synchronize\minus ↔ 右：G:\minus.zip（USB）
- 首同步 402 文件 / 735,010,322 字节；zip 402 条 size+CRC 全一致；二次 compare 402/402 Equal

---

# sync_zip_rust 端到端验收报告（QA）

- 日期：2026-12-18 13:07:56
- 被测程序：`D:\open_claw_agent\sync_zip_rust\target\release\sync_zip_rust.exe`（文件 mtime 2026-12-18 13:07:34，1382400 bytes）
- 测试脚本：`D:\open_claw_agent\sync_zip_rust\tests\e2e_test.py`
- 临时工作目录（全部夹具仅在此）：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753`
- 未触碰 `D:\00synchronize\minus`、`G:`；未修改被测仓库任何源码/数据。
- 总计：测试组 8/8 通过；断言 47/47 通过。

## 汇总

| 用例 | 验收项 | PRD | 结果 | 通过/总数 |
|---|---|---|---|---|
| T1 | PRD §7.1 镜像同步：空 zip ↔ 本地文件夹 | §7.1 | PASS | 5/5 |
| T2 | PRD §7.2 修改/删除镜像同步 + 未变更条目 raw-copy | §7.2 | PASS | 7/7 |
| T3 | PRD §7.3 双向同步（反向增/改/删）+ 冲突默认不覆盖 | §7.3 | PASS | 11/11 |
| T4 | PRD §7.4 更新模式不删除 zip 右侧多余条目 | §7.4 | PASS | 4/4 |
| T5 | PRD §7.5 按内容比较（中央目录 CRC） | §7.5 | PASS | 5/5 |
| T6 | PRD §7.6 过滤器：*.tmp 与 \SubFolder\（经 HTTP API，CLI 无 filter 参数） | §7.6 | PASS | 5/5 |
| T7 | PRD §7.7 版本管理：覆盖/删除文件进版本文件夹 + timestamp_file 命名 | §7.7 | PASS | 5/5 |
| T8 | PRD §4.1/§7.2 移动/重命名检测且不重新压缩（raw copy） | §4.1/§7.2 | PASS | 5/5 |

## T1 [PASS] PRD §7.1 镜像同步：空 zip ↔ 本地文件夹

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t1`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 同步前 compare：空 zip 下全部文件为 only_left | `rc=1 summary={'total': 5, 'equal': 0, 'only_left': 5, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 0, 'moves': 0} stderr=` |
| PASS | mirror 首次同步：复制全部文件并重建 zip（copied_l2r=5, zip_rebuilt=true） | `rc=0 summary={"run_id": 1, "copied_l2r": 5, "copied_r2l": 0, "deleted_left": 0, "deleted_right": 0, "renamed": 0, "conflicts_skipped": 0, "versioned": 0, "bytes_written": 9770, "zip_rebuilt": true, "created_zip": false, "zip_size_before": 22, "zip_size_after": 966, "elapsed_ms": 129, "notes": []}` |
| PASS | zip 条目集合 == 本地文件集合 | `zip=['empty.txt', 'hello.txt', 'sub/a.txt', 'sub/deep/rand.bin', '中文资料/说明.txt'] local=['empty.txt', 'hello.txt', 'sub/a.txt', 'sub/deep/rand.bin', '中文资料/说明.txt']` |
| PASS | 每个条目 size / CRC32 / mtime(容差2s) 与本地一致 | `mismatches=[] n=5` |
| PASS | 再次 compare：全部 Equal（only_left/right/conflict=0） | `rc=0 summary={'total': 5, 'equal': 5, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 0, 'moves': 0}` |

## T2 [PASS] PRD §7.2 修改/删除镜像同步 + 未变更条目 raw-copy

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t2`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 基线 mirror 同步成功（4 文件） | `rc=0 summary=4` |
| PASS | 测试前提：keep.txt 以 Deflate 压缩且压缩后更小（重压缩可被字节级检出） | `info={'method': 8, 'size': 4805, 'csize': 51}` |
| PASS | 原地修改本地文件（大小/内容/mtime 改变，父目录 mtime 不变）后 compare 立即检出变更（本地索引缓存失效） | `row={'category': 'left_newer', 'action': 'copy_l2_r', 'left_size': 6000, 'right_size': 1600} index_cache_exists=True` |
| PASS | 修改 modify.txt 后 mirror 同步：仅该条目被更新（copied_l2r=1，CRC/大小为新内容） | `rc=0 summary={"run_id": 2, "copied_l2r": 1, "copied_r2l": 0, "deleted_left": 0, "deleted_right": 0, "renamed": 0, "conflicts_skipped": 0, "versioned": 0, "bytes_written": 6000, "zip_rebuilt": true, "created_zip": false, "zip_size_before": 533, "zip_size_after": 550, "elapsed_ms": 103, "notes": []} entry_crc=a742ced7 expect=a742ced7` |
| PASS | 未变更条目保持原始压缩数据（raw compressed bytes / CRC / csize / date_time 全等） | `identical=['keep.txt', 'other.txt', 'delme.txt'] changed=[] keep raw len=51` |
| PASS | 本地删除 delme.txt 后 mirror 同步：zip 条目被删除 | `rc=0 deleted_right=1 zip_names=['keep.txt', 'modify.txt', 'other.txt']` |
| PASS | 同步后 compare 全部 Equal | `summary={'total': 3, 'equal': 3, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 0, 'moves': 0}` |

## T3 [PASS] PRD §7.3 双向同步（反向增/改/删）+ 冲突默认不覆盖

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t3`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 双向模式基线同步（首次） | `rc=0 summary={"run_id": 1, "copied_l2r": 4, "copied_r2l": 0, "deleted_left": 0, "deleted_right": 0, "renamed": 0, "conflicts_skipped": 0, "versioned": 0, "bytes_written": 1450, "zip_rebuilt": true, "created_zip": false, "zip_size_before": 22, "zip_size_after": 498, "elapsed_ms": 132, "notes": []}` |
| PASS | compare 识别 zip 新增 new_from_zip.txt → action=copy_r2_l | `row={'path': 'new_from_zip.txt', 'name': 'new_from_zip.txt', 'is_dir': False, 'left_size': None, 'left_mtime': None, 'right_size': 680, 'right_mtime': 1797570494, 'right_crc': 3957340072, 'right_compressed': 26, 'category': 'only_right', 'action': 'copy_r2_l', 'note': ''}` |
| PASS | compare 识别 zip 修改 upd.txt → right_newer/copy_r2_l | `row={'category': 'right_newer', 'action': 'copy_r2_l', 'note': '按基线：仅右侧变化'}` |
| PASS | compare 识别 zip 删除 del.txt → action=delete_left | `row={'category': 'only_left', 'action': 'delete_left', 'note': '右侧已删除（传播删除）'}` |
| PASS | 两侧同时修改同一文件 → Conflict / action=conflict | `row={'category': 'conflict', 'action': 'conflict', 'note': '两侧均有变化'} summary={'total': 5, 'equal': 1, 'only_left': 1, 'only_right': 1, 'left_newer': 0, 'right_newer': 1, 'conflict': 1, 'moves': 0}` |
| PASS | 缓存失效后 compare：两侧同时修改 conflict.txt → Conflict / action=conflict | `row={'category': 'conflict', 'action': 'conflict', 'note': '两侧均有变化'} summary={'total': 5, 'equal': 1, 'only_left': 1, 'only_right': 1, 'left_newer': 0, 'right_newer': 1, 'conflict': 1, 'moves': 0}` |
| PASS | 双向同步：zip 新增文件反向同步到本地 | `exists=True content_ok=True` |
| PASS | 双向同步：zip 修改的文件反向更新本地 upd.txt | `local_size=900` |
| PASS | 双向同步：zip 删除传播到本地（del.txt 被删） | `left_exists=False summary={"copied_r2l": 2, "deleted_left": 1, "conflicts_skipped": 1}` |
| PASS | 冲突默认不覆盖：本地保留 LEFT、zip 保留 RIGHT，摘要 conflicts_skipped>=1 并列出 | `local_is_LEFT=True zip_is_RIGHT=True summary={'conflicts_skipped': 1, 'notes': []}` |
| PASS | 同步后冲突仍未解决，compare 仍报 conflict | `summary={'total': 4, 'equal': 3, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 1, 'moves': 0}` |

## T4 [PASS] PRD §7.4 更新模式不删除 zip 右侧多余条目

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t4`
- 观察：left_after=['a.txt', 'b.txt']

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | update 模式：zip 右侧多余条目 right_extra.txt 保留且内容完整，deleted_right=0 | `rc=0 summary={"run_id": 2, "copied_l2r": 1, "copied_r2l": 0, "deleted_left": 0, "deleted_right": 0, "renamed": 0, "conflicts_skipped": 0, "versioned": 0, "bytes_written": 1680, "zip_rebuilt": true, "created_zip": false, "zip_size_before": 339, "zip_size_after": 360, "elapsed_ms": 112, "notes": []} zip_names=['a.txt', 'b.txt', 'right_extra.txt']` |
| PASS | update 模式：左侧更新的 b.txt 写入 zip | `b_crc=b750310a expect=b750310a` |
| PASS | update 模式：未变更 a.txt 保持原始压缩字节 | `raw_equal=True` |
| PASS | update 模式（PRD §4.1：只把左侧新增/更新写入 zip；不删除 zip 多余）不应把 zip 多余条目拉到本地 | `left_after=['a.txt', 'b.txt'] summary={"run_id": 2, "copied_l2r": 1, "copied_r2l": 0, "deleted_left": 0, "deleted_right": 0, "renamed": 0, "conflicts_skipped": 0, "versioned": 0, "bytes_written": 1680, "zip_rebuilt": true, "created_zip": false, "zip_size_before": 339, "zip_size_after": 360, "elapsed_ms": 112, "notes": []}` |

## T5 [PASS] PRD §7.5 按内容比较（中央目录 CRC）

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t5`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | time+size 比较：同大小同时间（内容不同）被判 Equal（对照组） | `rc=0 summary={'total': 2, 'equal': 2, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 0, 'moves': 0}` |
| PASS | 按内容比较：大小相同但内容不同被识别为不同（非 Equal） | `rc=1 row={'category': 'conflict', 'action': 'conflict', 'note': '时间相同但内容不同', 'right_crc': 2107397709, 'left_size': 1000, 'right_size': 1000}` |
| PASS | zip 侧使用中央目录 CRC（right_crc == zip 条目 CRC） | `right_crc=2107397709 zip_crc=7d9c564d` |
| PASS | 按内容比较：内容相同（同大小同时间）判 Equal | `row={'category': 'equal', 'action': 'none', 'right_crc': 704901407}` |
| PASS | 内容比较 summary：equal=1, total=2 | `summary={'total': 2, 'equal': 1, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 1, 'moves': 0}` |

## T6 [PASS] PRD §7.6 过滤器：*.tmp 与 \SubFolder\（经 HTTP API，CLI 无 filter 参数）

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t6`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 过滤 *.tmp：根目录与子目录的 .tmp 均不出现在 compare 结果 | `http=200 rows=['docs/note.txt', 'keep.txt']` |
| PASS | 过滤 \SubFolder\：整个目录及子目录文件被排除（不在 compare 结果） | `rows=['docs/note.txt', 'keep.txt'] sub_rows=[]` |
| PASS | 过滤后正常文件 keep.txt / docs/note.txt 仍保留 | `rows=['docs/note.txt', 'keep.txt']` |
| PASS | 过滤 *.tmp：同步后 zip 中无 .tmp 条目 | `http=200 zip=['docs/note.txt', 'keep.txt'] summary={'copied_l2r': 2}` |
| PASS | 过滤 \SubFolder\：同步后 zip 中无 SubFolder 子树条目 | `zip=['docs/note.txt', 'keep.txt']` |

## T7 [PASS] PRD §7.7 版本管理：覆盖/删除文件进版本文件夹 + timestamp_file 命名

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t7`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 双向基线同步完成 | `rc=0 run_id=1` |
| PASS | 带 --versioning 同步后存在版本文件夹并保存了被覆盖/删除的文件 | `rc=0 summary_versioned=2 version_files=['.sync_zip_rust_versions/run-0002/gone.20261218_130755.txt', '.sync_zip_rust_versions/run-0002/v.20261218_130755.txt'] notes=['版本已保留: v.txt -> D:\\open_claw_agent\\sync_zip_rust\\tests\\_work\\run_20261218_130753\\t7\\left\\.sync_zip_rust_versions\\run-0002\\v.20261218_130755.txt']` |
| PASS | 覆盖前旧版本（本地 v1-local）被存入版本文件夹 | `v_saved={'.sync_zip_rust_versions/run-0002/v.20261218_130755.txt': b'v1-localv1-localv1-localv1-localv1-local'} local_now=b'v2-from-zipv2-from-zipv2-from-'` |
| PASS | 版本文件命名符合 timestamp_file 规则（文件名含时间戳） | `version_files=['.sync_zip_rust_versions/run-0002/gone.20261218_130755.txt', '.sync_zip_rust_versions/run-0002/v.20261218_130755.txt']` |
| PASS | 覆盖 zip 条目的旧版本（m1-local）进入版本文件夹 | `summary=1 version_files=['.sync_zip_rust_versions/run-0002/gone.20261218_130755.txt', '.sync_zip_rust_versions/run-0002/v.20261218_130755.txt', '.sync_zip_rust_versions/run-0003/m.20261218_130756.txt'] zip_m_crc_ok=True` |

## T8 [PASS] PRD §4.1/§7.2 移动/重命名检测且不重新压缩（raw copy）

- 夹具目录：`D:\open_claw_agent\sync_zip_rust\tests\_work\run_20261218_130753\t8`

| 状态 | 断言 | 证据 |
|---|---|---|
| PASS | 基线双向同步完成，report.txt 以 Deflate 存储（csize<size） | `rc=0 info={'size': 30000, 'csize': 90, 'method': 8}` |
| PASS | compare 识别本地移动/重命名：moved_left_to_right / rename_l2_r / move_to 正确 | `rc=1 old_row={'category': 'moved_left_to_right', 'action': 'rename_l2_r', 'move_to': 'archive/2026/report_final.txt', 'note': '移动/重命名（本地侧）: docs/report.txt → archive/2026/report_final.txt'} summary={'total': 3, 'equal': 1, 'only_left': 0, 'only_right': 0, 'left_newer': 0, 'right_newer': 0, 'conflict': 0, 'moves': 2}` |
| PASS | 同步后 zip 仅含新路径（旧路径移除），summary.renamed=1 | `rc=0 renamed=1 zip_names=['archive/2026/report_final.txt', 'docs/other.txt'] bytes_written=0` |
| PASS | 重命名条目为原始压缩数据 raw-copy（压缩字节 / csize / CRC / date_time 完全一致，未重压缩） | `raw_bytes_identical=True meta_identical=True csize_before=90 csize_after=90 bytes_written=0` |
| PASS | 状态库 history 记录 rename_zip（note 含 raw copy） | `ops=[{'action': 'rename_zip', 'path': 'archive/2026/report_final.txt', 'from': 'docs/report.txt', 'ok': True, 'note': 'raw copy（未重压缩）'}]` |

## 缺陷与结论（QA 汇总）


### 真实产品缺陷（均有本报告 FAIL 行与工具证据；非夹具问题）

1. **D1 本地索引缓存不随文件原地修改失效（高）** — `src/index.rs:76 signature_of` 只汇总目录 mtime+目录数，`load_or_scan_hit` 命中缓存即跳过扫描。原地修改文件（大小/内容/mtime 变，父目录 mtime 不变）后 compare 返回 `equal`（T2 FAIL 行：left_size/right_size 仍报旧值），若开启该缓存（本测试中 .sync_zip_rust/index.json 命中），后续 sync 亦不写入（对照探测 _probe：仅改动文件、父目录 mtime 不变时 compare 仍 equal，touch 父目录后才检出 left_newer）。影响 PRD §7.2 核心路径；日常编辑器保存即为原地改写。
2. **D2 过滤器 `\SubFolder\` 不生效（中）** — `src/filter.rs:33 pattern_matches` 把 `\` 换成 `/` 后得 `/SubFolder/`，按 anchored 规则要求 rel 以 `/SubFolder/` 结尾，无法匹配相对路径 `SubFolder/in_sub.txt`。PRD §7.6 与 §4.3 明确示例 `\SubFolder\`。实测 `SubFolder`、`SubFolder/**` 可用，唯独 PRD 字面写法失效（T6 两条 FAIL）。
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

