# 调研：文件夹 ⇄ ZIP 同步 —— 案例、算法、规则、版本记录

日期：2026-12-17 | 关联：PRD.md（sync_zip_rust）

> 目标：双向同步（本地文件夹 ⇄ U盘 zip），支持子文件夹结构、文件移动/重命名不重写整个归档，需版本记录/同步状态记录。

## 1. 现有案例（可查证）

| 案例 | 类型 | 做法 | 对我们的启示 |
|------|------|------|--------------|
| Info-ZIP `zip -FS`（File Sync 模式） | 单向 文件夹→zip | 官方 man 页：“synchronizes the archive with the files on the OS, only replacing files in the archive if the file time or size of the OS file is different, adding new files, and deleting entries from the archive where there is no matching file.” 另有 `-u` update / `-f` freshen 两种增量模式（`update existing entries if newer …`）。 | 证明“按 时间/大小 判定变更”的最简规则可行；但它**单向**、无历史记录、每次会重写归档文件。 |
| FreeFileSync `sync.ffs_db` 同步数据库 | 双向 文件夹⇄文件夹 | 官方 manual：“Database files (sync.ffs_db) will be created after the first sync and be used to compare the current file system state against the last synchronization in order to determine the sync directions.” 比较方式按相对路径匹配；移动检测依赖“stable file IDs”（FAT/SFTP 不支持→自动回退为 copy+delete）。版本管理选项：Replace / Time stamp[File] / Time stamp[Folder]。 | 双向判方向必须靠“上次同步快照”(三路合并)。zip 条目没有文件 ID → 需自建指纹方案（CRC+大小+可选 hash）并接受启发式回退。 |
| aqtq314/ZipBackup（.NET 6，Windows） | 单向 文件夹→zip | README：“create a series of file named Contents.####.zip where #### is a token generated based on current month … to prevent rewriting the entire zip archive during periodic backup”；“Old archive files may still be modified in case where files need to be deleted.” | 思路：**分卷/分片归档**降低每次写放大；删除仍会动旧分片 → 我们用“追加+墓碑+定期合并”或 raw-copy 重建。 |
| AbelNP/OfflineSync（C# .NET Framework） | 单向（快照差分包） | README：目标机建快照 → 源机比对差异打包 zip（只含有差异的文件）→ 目标机核对、预览、套用、删除多余。 | 快照（manifest）驱动差分的思想与我们的同步 DB 一致；可借鉴“先预览再套用、套用后校验”。 |
| kareniel/folder-zip-sync、m0x3/sync-zip-to-folder 等 | 只是“把文件夹打包”或“解压到文件夹” | 无同步状态、无增量 | 只能算基础能力，不作为同步方案。 |
| Rust `zip` crate | 实现库 | `ZipWriter` 提供 `raw_copy_file` / `raw_copy_file_rename` / `raw_copy_file_to_path` / `raw_copy_file_touch`（docs.rs 确认）；`ZipArchive` 读中央目录。 | **移动/重命名条目可在重建归档时直接原样搬运压缩数据，不解压不重压缩** → “不用重写一份(压缩)”成立；“不重写文件”的限度见 §3。 |

## 2. 核心算法：三路状态同步（3-way merge over manifest）

```
base   = 上次成功同步后记录的清单（DB）
left   = 当前本地文件夹扫描（路径 → 大小, mtime, CRC32/内容hash, 文件ID）
right  = 当前 zip 中央目录解析（路径 → 大小, mtime, CRC32, 压缩方式, 压缩后大小, 偏移）
```

对每个相对路径 p，比较 base[p]、left[p]、right[p]：

| 情形 | 判定 | 动作（Two way） |
|------|------|----------------|
| left==base 且 right==base | 无变化 | 跳过 |
| left≠base 且 right==base | 左侧变更 | copy L→zip / 删除 zip 条目 |
| left==base 且 right≠base | 右侧变更 | copy zip→L / 删除本地 |
| 两侧均≠base 且 left==right | 已收敛 | 更新 base，跳过 |
| 两侧均≠base 且 left≠right | 冲突 | 标 Conflict，逐行决策（用左/用右/跳过/保留双方重命名） |
| base 缺失（首次） | 按 比较方式（时间+大小 / CRC / 大小）分类：仅左/仅右/左新/右新/相等 | 首次不删（双向保护） |
| base[p] 有，而 left/right 均缺失 | 删除传播 | 另一侧删除 |

- 判定相等：`mtime 差 ≤ 容差(默认2s)` 且大小相同（默认）；或 CRC32 相同（内容比较）；zip 中央目录带 CRC32，无需解压；本地文件流式算 CRC32 并行。
- 容差 2s 原因：zip DOS 时间 2 秒精度（PRD 4.2）；若写入扩展时间戳字段 0x5455 可写 UTC，但仍保留容差判等。

## 3. “移动/重命名不重写一份”的可行性与算法

### 3.1 ZIP 格式的物理约束（决定了下限）
- ZIP 是“本地文件头 + 压缩数据 + 中央目录（位于尾部）”。**条目名同时存在于本地头与中央目录**；改名/删条目/插入条目都会改变尾部中央目录，标准 zip 不能安全原地改中央目录 → 必须写新归档文件。
- 所以“完全不重写归档文件”在**标准单文件 zip** 上做不到；能做的是：**不解压、不重新压缩，直接把旧条目的压缩字节原样复制到新归档（raw copy）**。成本 ≈ 归档字节数的一次顺序拷贝，CPU 近似为 0；U盘顺序写 30MB/s 时 1GB 归档约 35 秒。
- 彻底的“不重写整个文件”只能靠改容器设计：分片归档（多 zip 部分，如 ZipBackup 的按月份片）或追加式（append-only）+ 墓碑。

### 3.2 推荐方案：**ZIP + 外部状态库（sidecar DB） + 重建时 raw copy**

1. **状态库位置**：zip 同目录 `<name>.zip.szr.json`（随 U 盘走） + 本地工作目录 `.sync_zip_rust/db.json` 镜像一份；两份不一致取“上次同步成功 且 校验通过”的一份；都缺失→首次同步模式（不删）。
2. **每条记录（BaseEntry）**：
   ```json
   {"path":"docs/a/b.txt","size":1234,"mtime_ns":1700000000,"crc32":3735928559,
    "content_hash":"blake3:...","zip_method":8,"zip_csize":501,"zip_offset":120348,
    "file_id":"vol:12-3456","last_sync":42,"state":"present"}
   ```
3. **移动检测（左侧文件夹）**：
   - 首选 Windows `FILE_ID_INFO`（volume serial + 128bit file index，NTFS/exFAT 可用，FAT32 无 → 回退）。
   - 回退：内容指纹 `(size, crc32[, blake3])`。对 base 中“已消失路径”与 left 中“新路径”做指纹匹配：
     - 指纹唯一匹配 → 判定 Move(src→dst)；
     - 多个路径相同指纹（如空文件/重复图） → 用目录相似度/最近 mtime 做一对一贪心配对，歧义则不移动，按 删除+新建 处理。
4. **移动检测（zip 侧）**：zip 条目没有文件 ID；用 sidecar 的 `crc32 + size(+hash)` 做同样指纹匹配。若条目是“zip 内重命名”，base 的旧路径消失、新路径新出现，指纹相同 → Move；用户只改 zip 内名称同样可被识别。
5. **执行 Move 的操作**：
   - 容器只有重建一途：`ZipWriter::raw_copy_file_rename(old_entry, new_name)` 直接复制压缩字节并写新名（**零重压缩**）；若只是本地侧子文件夹改名，右侧 zip 条目同步改名。
   - 若只是**目录改名**：zip 中每个条目路径前缀替换，同样 raw copy。
   - 本地侧 Move：`std::fs::rename` 原子；跨卷时 copy+delete。
6. **可选进阶**：
   - **追加式 zip**：更新/新增时把新条目追加到旧 zip 末尾，写新中央目录时保留旧条目（旧版本成为不可达数据）；删除仅在新中央目录中剔除。优点：单次同步只写“变更量”；缺点：文件膨胀，需“Compact（压缩回收）”操作（定期重建）。把该模式列为设置项 `zip_layout: rebuild | append_with_compact`。
   - **分片归档**：多个 `<name>.part000.zip` 按固定大小/月份切分，变更只碰所在分片；UI 合并展示为虚拟目录。列为后续扩展（P2）。
7. **zip→文件夹同步**：读中央目录，按需解压条目到本地；本地覆盖/删除走临时文件+原子重命名、回收站或版本目录；与左侧写入同一套状态库。

## 4. 子文件夹的同步规则
- 相对路径为唯一键，统一 `/`；大小写：Windows 文件夹不敏感，zip 条目可能大小写不同 → 用 case-fold 键并在冲突时提示。
- 目录条目（`dir/`）：zip 可能无显式目录项，由文件路径推导；空目录：需显式写目录条目才能保留（PRD 4.4 已有“保留空目录”）。
- 目录移动/重命名：等价于其下所有条目路径前缀变更，走 raw_copy_file_rename 批量处理（§3.5）。
- `..`、绝对路径、盘符条目拒绝（zip-slip 防护，PRD 3.2 已有）。
- 唯一文件不能同时是文件与目录（冲突检测：一侧 `a` 是文件，另一侧 `a/` 是目录 → 报冲突）。

## 5. 版本记录（History / Versioning）设计

### 5.1 同步历史（每轮同步一条 Run 记录）
```json
{"run_id":42,"started":"2026-12-17T10:00:00Z","direction":"two_way",
 "variant":"two_way","compare":"time_size","counts":{"copy_l2r":3,"copy_r2l":1,"delete_zip":2,"move":1,"conflict":0},
 "entries":[{"op":"rename","from":"a/x.txt","to":"b/x.txt","fingerprint":"crc32:...:size:1234"},
            {"op":"copy_l2r","path":"docs/y.md","size":...}]}
```
- 保存在 sidecar DB 的 `history` 数组（保留最近 N 轮，可配置），用于“撤销上次同步/查看变更日志”。
- 可提供导出 `sync-log.jsonl`。

### 5.2 文件版本（被覆盖/删除的文件保留副本）
- 三种策略对齐 FFS：`Replace` / `Time stamp [File]` / `Time stamp [Folder]`。
- 版本目录：本地 `left\.sync_zip_rust_versions\`（默认）；从 zip 侧被删/被覆盖条目先从旧 zip 解出到版本目录（zip 无法入回收站）。
- 版本记录项：`{orig_path, version_path, deleted_at, run_id, size, crc32}`。

### 5.3 冲突保留
- 逐行选择；默认“跳过”，支持“保留双方”：把较旧/右侧重命名为 `name.conflict-<YYYYMMDD-HHMMSS>.<ext>`。

## 6. 规则清单（汇总）
1. 初次同步无状态库 → 禁止自动删除任一侧（双向保护）。
2. 移动检测需状态库；无状态库或指纹歧义 → copy+delete 回退。
3. CRC32 是 zip 自带，内容比较无需解压即可完成；blake3 仅作为可选强指纹（写入 sidecar，不写入 zip 本体，避免破坏兼容性）。
4. 任何写入都走“临时文件 → 校验 → 原子重命名”，原 zip 不被就地截断。
5. 状态库在同步成功后原子更新；若同步中断，下次检测到临时/备份文件 → 提示恢复并保持旧 base（视为未完成）。
6. 每次同步前空间预检：新归档大小 ≈ 旧归档大小（raw copy 部分）+ 新增/更新条目压缩后大小 + 余量 10%；FAT32 4GB 限制检测。
7. 时间戳：写入时 DOS 时间（2s 精度）+ 可选 0x5455 扩展（UTC）；比较容差默认 2s。
8. 文件名编码：写 UTF-8（bit 11）；读时 UTF-8 失败回退 GBK(CP936)。
9. zip 条目无稳定 ID → 移动识别只能靠 sidecar 指纹；若 sidecar 丢失，移动退化为 删除+新增（用户可先做“重新基线”）。
10. 目录改名压缩为批量 raw rename，不做重压缩。

## 7. 对 PRD 的影响（已补充）
- 新增 §4.7 同步状态库与移动检测算法（三路合并、指纹、FileID、sidecar 格式）。
- 新增 §4.8 归档布局策略：`rebuild`（默认，raw copy）与 `append_with_compact`（可选）；分片列为 P2。
- 更新 4.1 Two way 描述：状态库作为必需；删除保护与移动回退规则。
- 验收标准补充：移动 1000 个文件时压缩字节不重新编码（可测 CPU 时间/归档内数据偏移复用）；子目录改名只 raw rename。

## 8. 参考链接
- Info-ZIP zip 手册（-FS / -u / -f 模式）：https://manpages.debian.org/bookworm/zip/zip.1.en.html
- FreeFileSync 手册：https://freefilesync.org/manual.php?topic=synchronization-settings ; ?topic=comparison-settings
- Flathub FreeFileSync 清单：D:\open_claw_agent\org.freefilesync.FreeFileSync\org.freefilesync.FreeFileSync.yml
- Rust zip crate ZipWriter API：https://docs.rs/zip/latest/zip/write/struct.ZipWriter.html
- aqtq314/ZipBackup：https://github.com/aqtq314/ZipBackup
- AbelNP/OfflineSync：https://github.com/AbelNP/OfflineSync
- kareniel/folder-zip-sync：https://github.com/kareniel/folder-zip-sync
