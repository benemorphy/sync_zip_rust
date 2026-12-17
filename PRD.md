# PRD：sync_zip_rust —— 本地文件夹 ↔ U盘 ZIP 归档同步工具

| 项目 | 内容 |
|------|------|
| 产品名 | sync_zip_rust |
| 版本 | v0.1（PRD 草案） |
| 日期 | 2026-12-16 |
| 参考产品 | FreeFileSync 14.13（Flathub 清单 + 官方手册） |
| 技术栈 | Rust 2021 edition（工具链 cargo/rustc 1.95.0，对齐 files_browser） |
| 目标平台 | Windows 10/11 优先（U 盘盘符），可移植单 exe |

---

## 1. 背景与目标

### 1.1 背景

用户经常把资料备份到 U 盘；为了节省空间或保护隐私，U 盘上的内容常常以 **zip 归档文件** 形式保存，而不是散装文件夹。
FreeFileSync 只能比较两个文件夹（或挂载的卷），无法把一个文件夹和一个 zip 文件当作左右两侧来比较和同步。

### 1.2 产品目标

1. **把一个本地文件夹与 U 盘上的一个 zip 归档当作一对同步对象**：
   - 左侧（Left）：本地普通文件夹。
   - 右侧（Right）：U 盘上的 zip 文件，UI 中展开为虚拟文件夹树。
2. 提供与 FreeFileSync 类似的同步选项：双向 / 镜像 / 更新 / 自定义规则，以及比较方式、过滤器、版本管理、错误处理等。
3. 提供与 FreeFileSync 类似的界面：左右双栏对比表格、颜色分类、同步方向图示、设置对话框、进度窗口、批量任务。
4. 安全第一：zip 归档重写必须原子化，U 盘拔出、断电、空间不足不能损坏原归档。
5. 单二进制、纯本地、无外部依赖（不依赖系统 7-Zip / Python），支持中文文件名（含 GBK 旧 zip 兼容）。

### 1.3 非目标（本期不做）

- 网络同步（SFTP / FTP / SMB / 云盘）。
- 加密 zip / 分卷 zip / 7z / rar（遇到加密或分卷归档时明确报错，不尝试写入）。
- 非 Windows 平台（Linux / macOS 留到后续，架构上保持可移植）。
- 文件内容级别的文本合并工具（冲突只做整文件选择）。
- 与 FreeFileSync 的 `.ffs_*` 配置/数据库格式互通（仅借鉴概念，格式自研）。

---

## 2. 参考依据（FreeFileSync / Flathub）

- Flathub 仓库 `flathub/org.freefilesync.FreeFileSync` 是打包清单，不是上游源码仓；它包含 `org.freefilesync.FreeFileSync.yml`（依赖 p7zip v17.05，下载 FreeFileSync 14.13 预编译包）、桌面文件、appdata 与图标。
- 产品介绍（appdata）：FreeFileSync 是可视化的文件夹比较与同步软件，“只传输最少需要的数据”。
- 官方手册给出的关键概念（PRD 直接借鉴）：
  - 同步变体：Two way（双向，依赖 `sync.ffs_db` 数据库）、Mirror（左为源、右为目标的精确镜像）、Update（只增改不删）、Custom（按文件类别或数据库检测到的变更自定义动作）。
  - 移动文件检测：依赖数据库 + 文件系统稳定文件 ID，首次同步不可用，不支持时回退为“复制 + 删除”。
  - 比较变体：按“文件时间与大小”、按“文件内容”、按“文件大小”。
  - 过滤器：include/exclude，支持 `*`、`?`、`|` 或换行分隔，大小写不敏感。
  - 文件版本管理：删除处理选 Versioning，命名约定有 Replace / Time stamp [File] / Time stamp [Folder]。
  - 全局专家设置：文件时间容差默认 2 秒（FAT/FAT32 时间精度）、后台优先级、同步期间锁定目录（`sync.ffs_lock`）、复制后校验文件。
  - RealTimeSync：监视目录（含 U 盘插入）并在空闲时间后触发批量任务；批量任务可配合系统计划任务。

---

> 补充调研（案例/算法/规则/版本记录）：见 `RESEARCH_zip_sync.md`（Info-ZIP `zip -FS` / `-u` / `-f` 增量模式、FreeFileSync `sync.ffs_db` 三路合并与版本管理、ZipBackup 分片归档、OfflineSync 快照差分、Rust zip `raw_copy_file*`）。

## 3. 核心领域模型

### 3.1 同步对（Folder Pair）

| 字段 | 说明 |
|------|------|
| `left` | 本地文件夹绝对路径 |
| `right` | U 盘上 zip 文件的绝对路径（如 `E:\backup\docs.zip`） |
| `pair_name` | 可选显示名 |
| 每对独立的比较/过滤/同步设置 | 支持多对（同一窗口列出多个同步对） |

首个同步对默认 `left = 本地文件夹`，`right = zip`；支持“交换两侧”（含方向语义整体翻转）。

> 说明：左侧固定为普通文件夹、右侧固定为 zip。若未来需要“文件夹 ↔ 文件夹”，按同一抽象扩展。

### 3.2 虚拟文件视图（ZipFs）

把 zip 归档映射为只读目录树 + 条目元数据：

- 路径规范化：统一用 `/` 分隔，忽略前导 `/`；拒绝 `..` 越界条目（安全审计）。
- 目录条目：zip 中可能没有显式目录项（`dir/`），由文件条目路径推导出目录树。
- 条目元数据：相对路径、未压缩大小、修改时间、CRC32（32bit）、压缩方式、压缩后大小、是否目录。
- 文件名解码：优先 UTF-8（general purpose flag bit 11）；否则尝试 GBK/CP936 解码（兼容 Windows 中文 zip），仍失败保留原始字节转义显示并在日志中提示。
- 不支持：加密条目（flag bit 0 置位）、分卷 zip、未知压缩算法。打开时检测并给出明确错误。
- 支持 Zip64（条目数 > 65535 或总大小 > 4GB）。

### 3.3 比较结果分类（CompareCategory）

| 分类 | 含义 | 显示颜色（参考 FFS） |
|------|------|------|
| Equal | 两侧相同 | 默认（灰/黑） |
| LeftOnly | 仅左侧有 | 蓝色（右侧新建） |
| RightOnly | 仅右侧有 | 蓝色（左侧新建/复制） |
| LeftNewer | 两侧都有，左侧较新 | 黄色（更新右侧） |
| RightNewer | 两侧都有，右侧较新 | 黄色（更新左侧） |
| Conflict | 时间相同但内容/大小不同（双向模式下表示两侧自上次同步后均变化） | 红色，需用户决策 |
| DiffContent | 按内容比较时不相同 | 黄色 |
| DiffSize | 仅按大小比较时不相同 | 黄色 |

### 3.4 建议动作（Action）

`None` / `CopyL2R`（本地→zip 写入/更新）/ `CopyR2L`（zip→本地解出）/ `DeleteLeft` / `DeleteRight`（从 zip 删除条目）/ `Move`（配合数据库做移动）/ `Conflict`（待用户选择）。

---

## 4. 功能需求

### 4.1 同步变体（Synchronization Variant）

| 变体 | 行为 | 依赖 |
|------|------|------|
| Two way 双向 | 两侧变更双向流动（新建/更新/删除）；需数据库判断方向 | 同步数据库 |
| Mirror 镜像 | 左侧为源，右侧 zip 变为左侧的精确副本；右侧多余条目删除 | 无（可选数据库） |
| Update 更新 | 只把左侧新增/更新的文件写入右侧 zip；不删除 zip 中多余条目 | 无 |
| Custom 自定义 | 用户按分类/变更类型指定动作 | 可选数据库 |

- 支持 `Detect Moved Files`：开启后，若左侧文件被重命名/移动，zip 侧优先做“重命名条目”而非重压缩复制；zip 条目没有稳定文件 ID，实现上按数据库记录的 `(size, crc)` 指纹 + 仅发生一次路径变化进行启发式匹配，未命中时自动回退为复制+删除。
- 首次同步无数据库，不进行移动检测（与 FFS 一致）。
- 双向模式删除保护：若数据库缺失/不匹配，禁止直接删除任一侧文件，必须先完成一次“基线同步”或由用户确认。

### 4.2 比较方式（Comparison Settings）

| 方式 | 判定相等条件 | 适用场景 | 说明 |
|------|--------------|----------|------|
| 文件时间与大小（默认） | mtime 差 ≤ 容差（默认 2s）且大小相同 | 日常备份 | zip 条目时间精度仅 2s，需容差 |
| 文件内容 | 大小相同且 CRC32 相同 | 一致性核验 | zip 中央目录自带 CRC32，无需解压即可比较；本地文件需流式计算 CRC32（并行） |
| 文件大小 | 大小相同 | 无可靠时间时 | 最快，可能漏检 |

- 全局设置 `FileTimeTolerance` 默认 2 秒（参考 FreeFileSync，兼容 FAT/FAT32）。
- 时间戳策略：写入 zip 时保留本地文件的 mtime（转换为 zip DOS 时间，2 秒精度；如可写扩展时间戳字段 0x5455 则写入 UTC 时间）；比较时统一按容差判断。前端显示完整时间并标注“zip 精度 2 秒”。
- 比较必须“只读”：打开 zip 仅读取中央目录/必要内容，不产生任何写入。

### 4.3 过滤器（Filters）

- 语法参考 FreeFileSync：include / exclude 两个列表；每条是相对于同步对根目录的路径；`*` 任意字符，`?` 单字符，`|` 或换行分隔多条；大小写不敏感。
- 示例：`*.tmp | *.bak | *\thumbs.db`、`\SubFolder\`、`*\temp*`。
- 默认排除：`*.tmp`、`~$*`、`.DS_Store`、`Thumbs.db`、`desktop.ini`、以及本工具的数据库/锁/临时文件。
- 每个同步对可单独设置过滤；设置界面提供实时预览与正则/通配符校验。
- 被排除的目录在扫描时不深入（性能优化）；被排除的文件在对比结果中不显示（或可选“显示灰色”）。

### 4.4 Zip 写入设置（Zip Options）

| 项目 | 选项 / 默认 | 说明 |
|------|-------------|------|
| 压缩方式 | Deflate（默认）/ Store | 对已压缩格式（jpg/png/mp4/zip/docx 等）默认 Store，避免无效压缩 |
| 压缩级别 | 0–9 / 默认 6 | 可配置 |
| 中文文件名 | UTF-8 写入（默认，置 bit 11）；兼容读取 GBK | — |
| 大文件 | Zip64 自动启用 | 归档本身不能落到 FAT32 4GB 上限（超限则预检报错） |
| 时间戳 | 保留源 mtime | 写入 DOS 时间 + 可选扩展字段 |
| 空目录 | 保留（写目录条目） | 可配置“忽略空目录” |
| 元数据 | 不保留 ACL/ADS | 可保留 Unix 权限位（非 Windows 来源时） |

### 4.5 同步执行与安全（核心）

**写入模型**：zip 无法安全地原地随机写，因此每次同步都采用“重建归档 + 原子替换”：

1. **预检**：检查 U 盘存在、可写、剩余空间 ≥ 预计新 zip 大小 × 1.1 + 固定余量；检查 FAT32 单文件 4GB 上限；检查锁文件；检查所有待读本地文件可读。
2. **计划生成**：把对比结果与规则合成为有序操作列表，并在 UI 上先展示（写前预览，用户确认或自动确认）。
3. **写临时归档**：在 zip 同目录写 `<name>.zip.szr_tmp_<pid>`。
   - 未变更条目：从旧 zip **原始流复制**（不重新压缩、不改变 CRC 与时间戳），保证性能。
   - 新增/更新条目：流式压缩写入，计算 CRC32 与大小。
   - 删除条目：跳过不写。
4. **校验**：写完后重新打开临时 zip 校验中央目录、条目数、每个变更条目 CRC32；若开启 `VerifyCopiedFiles` 则逐一回读校验。
5. **原子替换**：`fsync` 后重命名原 zip 为 `<name>.zip.szr_bak`，再把临时文件重命名为正式名；成功后删除备份（或在设置中保留备份）。
6. **崩溃恢复**：启动/打开同步对时检测遗留 `*.szr_tmp_*`、`*.szr_bak`：若正式 zip 缺失而备份存在，提示恢复；若正式 zip 完好则提示清理临时文件。任何情况下原 zip 不被就地截断。
7. **取消/出错**：立即丢弃临时文件，原 zip 不受影响；支持“忽略错误继续 / 遇到第一个错误即停止 / 自动重试 N 次”。
8. **锁目录**：同步期间在本地文件夹与 zip 旁各写锁文件（`sync_zip_rust.lock`，含 PID、主机名、时间、随机令牌）；检测到活动锁则排队或拒绝并提示；崩溃遗留的过期锁可自动清理。

**反向（zip → 本地）写入**：同样先写临时文件再原子重命名到本地；遵循删除处理设置。

**删除处理（Deletion Handling）**：

| 选项 | 说明 |
|------|------|
| 回收站（默认，仅本地可删时可用） | 本地删除进 Windows 回收站；zip 删除无法进回收站 → 走版本管理或永久删除，需在 UI 明示 |
| 版本管理（Versioning） | 被删除/覆盖的文件保存到版本文件夹：`Replace` / `Time stamp [File]` / `Time stamp [Folder]`，与 FFS 一致 |
| 永久删除 | 直接丢弃 |

- 版本文件夹可在本地或 U 盘（默认本地 `left\.sync_zip_rust_versions\`），保留相对目录结构；从 zip 删除的条目在覆盖/删除前先解出到版本目录（Zip 侧版本管理特殊处理：需要从旧 zip 读取原条目内容）。

**冲突处理**：双向模式下两侧均有变化 → 标记 `Conflict`；默认动作 `None`（跳过并在摘要中列出），支持在对比表中逐行选择“用左侧/用右侧/跳过/重命名保留双方（`conflict_<时间戳>_<文件名>`）”。

### 4.6 界面设计（对齐 FreeFileSync 布局与交互）

#### 4.6.1 主窗口

```
┌───────────────────────────────────────────────────────────────────────────┐
│ 菜单: 文件(F)  操作(A)  工具(T)  帮助(H)                                  │
│ 工具栏: [比较 F5] [同步 F9] [设置 ⚙] [过滤] [交换 ⇄] [＋同步对] [保存] [加载] │
├───────────────────────────────────────────────────────────────────────────┤
│ 同步对1  [C:\Users\me\docs             ] ⇄  [E:\backup\docs.zip          ] │
│         [ 浏览... ] [删除 ]   (右侧显示 zip 徽标 / 已连接 U 盘: E:)       │
├───────────────────────────────────────────────────────────────────────────┤
│ 文件名(相对路径)          │ 左侧: 大小 / 修改时间      │ 右侧(ZIP): 大小 / 时间 │
│ ▶ 图片/                   │                            │                        │
│   a.jpg                   │  1.2 MB  2026-12-01 10:00  │  1.2 MB  12-01 10:00   │ 灰(相同)
│   b.jpg  ← 新建           │  2.3 MB  2026-12-10 09:12  │  —                     │ 蓝(复制到右侧)
│   c.txt  ← 更新           │  5 KB    2026-12-14 18:00  │  4 KB    12-10 15:00   │ 黄(左较新)
│   d.md   ← 冲突           │  8 KB    2026-12-15 12:00  │  7 KB    12-15 12:00   │ 红(冲突)
│   old.zip                 │  —                         │  900 KB  12-01          │ 红(删除)
├───────────────────────────────────────────────────────────────────────────┤
│ 图例: ■相同 □仅左 ■仅右 ■左新 ■右新 ■冲突       统计: 新增 2 更新 1 删除 1 冲突 1 │
│ 状态栏: 就绪 | 已比较 1,204 个文件（0.8s） | 待传输 3 个（12.4 MB）        │
└───────────────────────────────────────────────────────────────────────────┘
```

- 树形表格：目录可展开/折叠，支持按列排序、全选/反选、右键菜单（用左侧、用右侧、跳过、打开所在文件夹、复制路径）。
- 每行显示建议动作图标（→ / ← / × / ！）和复选框（用户可取消某条操作）。
- 顶部同步对区域可折叠/切换多个同步对；右侧路径输入框旁提供“选择 zip”文件对话框（过滤 `.zip`，支持“新建 zip 归档”）。
- 比较前若同步对配置被修改（路径/设置变化），状态标为“需重新比较”。
- 中文界面优先（可预留 i18n，文案集中在资源文件）。

#### 4.6.2 设置对话框（选项卡）

1. **同步**：变体选择（带方向示意图：双向 ⇄ / 镜像 → / 更新 ↗ / 自定义）、Detect Moved Files、使用数据库、自定义规则编辑表、冲突默认策略。
2. **比较**：比较方式（单选）、时间容差（秒）。
3. **过滤**：包含 / 排除文本框（多行，支持 `|`）、默认规则按钮、规则校验。
4. **版本管理**：删除处理方式、版本文件夹路径、命名约定（Replace / 时间戳[文件] / 时间戳[文件夹]）、保留天数（可选）。
5. **ZIP**：压缩方式/级别、中文文件名编码、空目录、Zip64、时间戳策略、写前备份。
6. **系统**：错误处理（忽略错误 / 立即停止 / 重试次数）、后台优先级、同步期间锁定、复制后校验、并行线程数。

#### 4.6.3 进度窗口

- 当前文件名（左侧→右侧）、单个文件进度条、总体进度条（已处理/总数、字节）、瞬时速度、已用/剩余时间。
- 按钮：暂停/继续、取消（安全终止，清理临时 zip）、查看日志。
- 完成后弹出摘要：新增/更新/删除/冲突/错误 数量，耗时，打开日志，打开目标文件夹；“关闭”后主窗口自动重新比较。

#### 4.6.4 批量任务与实时同步（类比 FFS .ffs_batch / RealTimeSync）

- 配置保存为 `.szr.json`（同步对 + 设置）；批量任务保存为 `.szr_batch`（含“静默运行、完成后自动关闭、忽略错误/遇错停止”选项）。
- CLI：`sync_zip_rust.exe --batch <file.szr_batch> [--minimized] [--auto-close] [--log <path>]`；`--compare` 仅比较并输出退出码（0=一致，1=有差异，2=错误）。
- 实时同步/自动触发：启动时检测到 U 盘插入/zip 出现，或监视本地目录变更（默认空闲 10 秒防抖）后触发批量同步；可通过计划任务 + CLI 实现开机/定时同步。
- U 盘未插入时：对应同步对在 UI 显示为“未连接”，比较/同步按钮禁用并提示；不会误创建空路径。

---

### 4.7 同步状态库与移动检测（三路合并算法，见 RESEARCH_zip_sync.md §2–§3）

- **状态库**：zip 同目录 `<name>.zip.szr.json`（随 U 盘移动）+ 本地 `.sync_zip_rust/db.json` 镜像；记录上次成功同步后每条目的 `path / size / mtime / crc32 / zip csize+offset / file_id / state`、`run` 历史（最近 N 轮）与版本记录。两份不一致时以校验通过且 `run_id` 最大者为准；均缺失 → 首次同步模式（禁止自动删除）。
- **三路判定**：`base`（DB 快照）、`left`（本地扫描）、`right`（zip 中央目录）逐一比较相对路径：
  - 单侧变化 → 该侧流向另一侧（新建/更新/删除）；
  - 两侧变化且两侧新值相同 → 视为已收敛，更新 base；
  - 两侧变化且不同 → `Conflict`，逐行决策（用左/用右/跳过/保留双方重命名）；
  - base 缺失（首次）→ 按比较方式分类（仅左/仅右/左新/右新/相等），首轮不删。
- **移动/重命名识别**：
  - 本地侧：优先 Windows `FILE_ID_INFO`（卷序列号 + 128bit 文件索引，NTFS/exFAT）；FAT32 等不可用时回退指纹 `(size, crc32[, blake3])`；指纹多义时用目录相似度/mtime 贪心一对一匹配，歧义则按“删除+新建”。
  - zip 侧：条目无文件 ID，仅用 sidecar 中 `crc32 + size(+hash)` 指纹匹配（旧路径消失、新路径出现且指纹一致 → Move）。
  - 目录移动/重命名：等价于其下全部条目路径前缀变更，批量处理。
  - 回退：无状态库或无法唯一匹配时，降级为 copy+delete（与 FreeFileSync 手册中 FAT/SFTP 无稳定文件 ID 时的回退一致）。
- **Move 的执行代价**：zip 容器无法原地改名（条目名同时在本地头与尾部中央目录），重建归档时必须用 `ZipWriter::raw_copy_file_rename`（Rust zip crate 已提供）**原样复制压缩字节**；不解压、不重新压缩、CRC 与时间戳不变。目录改名同理批量 raw copy。

### 4.8 归档布局与写放大控制

| 布局 | 说明 | 状态 |
|------|------|------|
| `rebuild`（默认） | 每次同步重建 zip：未变更/移动条目 raw copy 压缩字节；新增/更新条目流式压缩；删除条目跳过。临时文件校验后原子替换。 | P0 |
| `append_with_compact`（可选） | 新增/更新条目追加到归档尾部，新中央目录保留旧条目；删除仅从新中央目录剔除（成不可达数据）；提供 `Compact` 操作彻底回收。单次同步写入量≈变更量。 | P1，设置项 |
| 分片归档（参考 ZipBackup `Contents.####.zip`） | 按固定大小/时间片拆成多个 zip 部件，变更只触及所在分片；UI 合并为虚拟目录。 | P2 扩展 |

- 空间预检：预计新 zip 大小 ≈ 未变更条目压缩后大小之和 + 新增/更新条目估算 + 10% 余量；检测 FAT32 单文件 4GB 上限与 Zip64。
- 写放大基准（验收用）：归档 1GB、移动 1000 个小文件（内容不变）时，**不得对任何条目重新压缩**（可用压缩字节偏移复用与 CPU 时间验证）。

## 5. 技术架构（参考 files_browser 的 Rust 环境）

### 5.1 环境事实（已核实）

- `cargo 1.95.0 (f2d3ce0bd 2026-03-21)`，`rustc 1.95.0 (59807616e 2026-04-14)`。
- `files_browser`：`Cargo.toml` `edition = "2021"`，`name = "files_browser"`, `version = "0.3.0"`，仅两个依赖（`pulldown-cmark = "0.10"`、`lopdf = "0.44"`）；`src/main.rs` + `src/pdf2html.rs`；前端静态资产本地内置，单二进制，`cargo build --release` 产出 `target/release/files_browser.exe`；Windows 用 `start_*.bat` 启动。
- 参考约定：**不使用 Web 框架**，用 `std::net::TcpListener` 写轻量 HTTP 服务；**前端 HTML/CSS/JS 资产通过 `include_str!`/`include_bytes!` 嵌入 exe**，无 CDN、无外部运行时；启动后自动打开默认浏览器；默认端口可由命令行参数覆盖。

### 5.2 本项目架构

```
sync_zip_rust.exe [--port 8900] [--no-open] [--batch file] [--compare]
 ├─ HTTP 服务器 (std::net, 静态资源 + JSON API)   ← 参照 files_browser
 ├─ 前端 (嵌入式 HTML/CSS/JS, 无框架)
 │    └─ 主窗口 / 设置对话框 / 进度 / 批量保存
 └─ 核心库
      ├─ config.rs    配置模型、.szr.json 读写
      ├─ vfs.rs       文件系统抽象: LocalFs / ZipFs
      ├─ compare.rs   比较引擎、分类、决策矩阵
      ├─ filter.rs    include/exclude 通配过滤器
      ├─ zip_ops.rs   zip 读写、raw copy、编码处理
      ├─ sync.rs      计划执行、临时文件、校验、原子替换、锁
      ├─ versioning.rs 版本管理
      ├─ db.rs        同步数据库 (JSON)
      ├─ log.rs       日志 (文本/CSV)
      └─ watcher.rs   目录监视/U盘插入检测（可选, 阶段 M5）
```

- 依赖建议（在实施时锁定版本并写入 `Cargo.lock`，保持精简）：
  - `zip`（读写 zip、raw copy、deflate、UTF-8/编码支持；特性按需启用，待验证当前版本 API）
  - `crc32fast`（本地文件内容比较/校验）
  - `serde` + `serde_json`（配置、API、数据库）
  - `walkdir`（本地目录遍历，含长路径处理）
  - 可选 `time`/`chrono`（时间格式化），可选 `notify`（实时监视）；不使用 tokio/axum/tauri。
- 构建：`cargo build --release` → `target/release/sync_zip_rust.exe`；提供 `start_sync_zip_rust.bat`（默认端口 8900，`--no-open` 可选）。
- 端口：默认 `8900`（避开 files_browser 的 8899）；若被占用则自动探测下一个可用端口并打印实际 URL。
- 线程模型：HTTP 请求线程 + 同步任务线程；进度通过内存状态 + `GET /api/job/{id}` 轮询（或 SSE）；对比扫描可按 CPU 核数并行计算本地 CRC；同步写入按磁盘 IO 顺序执行、可暂停/取消。
- 长路径：Windows 下对超过 260 字符的本地路径使用 `\\?\` 前缀（规范化后传入 Win32 API）；zip 内路径不受此限。

### 5.3 配置文件与数据格式（草案）

`.szr.json`：

```json
{
  "schema": "sync_zip_rust.config/1",
  "global": {
    "file_time_tolerance_secs": 2,
    "error_handling": "stop",        // stop | ignore | retry
    "retry_count": 3,
    "run_with_background_priority": false,
    "lock_directories_during_sync": true,
    "verify_copied_files": false
  },
  "pairs": [{
    "name": "docs",
    "left": "C:/Users/me/docs",
    "right": "E:/backup/docs.zip",
    "sync_variant": "two_way",      // two_way | mirror | update | custom
    "compare_variant": "time_size", // time_size | content | size
    "detect_moved_files": true,
    "use_database": true,
    "filters": { "include": "", "exclude": "*.tmp | *.bak | \\thumbs.db" },
    "deletion": { "mode": "versioning", // recycle_bin | versioning | permanent
                  "version_folder": "C:/Users/me/docs/.sync_zip_rust_versions",
                  "naming": "timestamp_file" },
    "zip": { "compression": "deflate", "level": 6, "store_media": true, "utf8_names": true,
             "keep_empty_dirs": true, "write_backup": true }
  }]
}
```

同步数据库：`<left_folder>\.sync_zip_rust\sync.db.json`（可按设置迁移到 zip 旁 `<zip>.szr_db`），结构为相对路径 → `{ "left": {size, mtime_ns, crc}, "right": {size, mtime, crc}, "last_sync_utc": "...", "action": "..." }`，用于双向方向判断、删除检测与移动检测。写入数据库也必须临时文件 + 原子重命名，并带版本号与 schema 迁移。

> 状态库（sidecar）的存放位置、完整 schema、原子写、缓存失效与双副本冲突策略见 §5.5。

### 5.4 HTTP API（草案）

| 方法/路径 | 用途 |
|-----------|------|
| `GET /` | 主界面 HTML |
| `GET /static/*` | 嵌入式 JS/CSS/图标 |
| `GET /api/fs/roots` | 列出可用盘符/卷（U 盘识别） |
| `POST /api/browse` | `{kind: local|zip, path}` → 目录/条目列表（zip 浏览只读） |
| `POST /api/compare` | `{pairs, settings}` → 行列表 + 分类 + 统计（支持 job 异步 + 进度） |
| `POST /api/plan` | 生成/校验操作计划（dry-run） |
| `POST /api/sync` | 执行同步，返回 job_id |
| `GET /api/job/{id}` | 进度、当前文件、速度、日志尾部、错误 |
| `POST /api/job/{id}/pause|cancel` | 暂停 / 取消 |
| `POST /api/config/save` / `GET /api/config/load` | 配置读写 |
| `POST /api/validate/filter` | 过滤器语法校验 |

所有写操作接口只接受本地回环地址（绑定 `127.0.0.1`）；若需额外防护，可加一次性随机 token（启动时打印 URL 携带）。

---

### 5.5 同步状态库（sidecar db）—— 版本信息 / 上次比较结果 / 同步记录

**回答：可以，而且这是双向同步的必需件**（FreeFileSync 同样用 `sync.ffs_db`）。JSON 与轻量 SQLite 二选一，默认 JSON（体积小、可读、可随 U 盘走）。

#### 5.5.1 存放位置（两个副本 + 一个主副本）

| 文件 | 位置 | 作用 |
|------|------|------|
| 主副本 | `<zip 同目录>/<zip名>.szr_state.json`（如 `E:\backup\docs.zip.szr_state.json`） | 随 U 盘移动；换机器同步也能读到“上次状态” |
| 本地镜像 | `<left>\.sync_zip_rust\state.json` | U 盘未插入/主副本丢失时的备用；也用于本地快速校验 |
| 写前备份 | 上述两者旁 `<name>.bak`（保留上一版） | 写到一半崩溃可回退 |
| 可选 SQLite | `<zip名>.szr_state.db`（单文件，WAL 关闭，`PRAGMA sync`） | 条目 > 5 万时切换；schema 与 JSON 一一对应（表 `base` / `runs` / `compare_cache` / `versions`） |

- 配置文件（应用设置/同步对列表）单独存：`<exe 目录>\sync_zip_rust.config.json`，或 `%APPDATA%\sync_zip_rust\config.json`；**不放进 zip，也不放 U 盘**（避免不同机器设置互相污染）。
- 状态库默认**不写进 zip 本体**（保持 zip 可被任何解压工具直接使用）；若用户勾选“自包含”，额外向 zip 写一个 `.szr_state.json` 条目（仅作备份，读取时仍优先外部文件）。

#### 5.5.2 JSON schema（schema = `sync_zip_rust.state/1`）

```json
{
  "schema": "sync_zip_rust.state/1",
  "pair_id": "sha1(left|right) 前16位",
  "left_root": "C:/Users/me/docs",
  "right_zip": "E:/backup/docs.zip",
  "zip_identity": { "size": 104857600, "mtime_ns": 1734500000000000000, "entry_count": 1200 },

  "run_counter": 42,
  "last_sync": {
    "run_id": 42, "started_utc": "2026-12-17T10:00:00Z", "finished_utc": "2026-12-17T10:00:35Z",
    "variant": "two_way", "compare": "time_size", "result": "success",
    "counts": { "copy_l2r": 3, "copy_r2l": 1, "delete_zip": 2, "move": 1, "conflict": 0, "equal": 1140 }
  },

  "base": {
    "docs/a/b.txt": {
      "size": 1234, "mtime_ns": 1734500000000000000, "crc32": 3735928559,
      "zip_method": 8, "zip_csize": 501, "zip_offset": 120348,
      "file_id": "12-3456", "hash": "blake3:...", "state": "present",
      "last_sync_run": 42
    }
  },

  "last_compare": {
    "at_utc": "2026-12-17T11:30:00Z", "run_id": 42,
    "signature": { "left_root_mtime_ns": 1734600000000000000, "zip_size": 104857600, "zip_mtime_ns": 1734500000000000000 },
    "counts": { "equal": 1140, "left_only": 2, "right_only": 1, "left_newer": 3, "right_newer": 0, "conflict": 0 },
    "entries": [ { "path": "docs/new.md", "cat": "left_only", "action": "copy_l2r" } ]
  },

  "history": [
    { "run_id": 42, "at_utc": "...", "result": "success", "ops": [
        { "op": "rename", "from": "a/x.txt", "to": "b/x.txt", "fingerprint": "crc32:3735928559:size:1234" },
        { "op": "copy_l2r", "path": "docs/y.md", "size": 2048 } ] }
  ],

  "versions": [
    { "orig_path": "docs/old.md", "version_path": ".sync_zip_rust_versions/2026-12-17_100035/docs/old.md",
      "run_id": 42, "at_utc": "...", "reason": "overwritten", "size": 500, "crc32": 123 }
  ]
}
```

- `base` = 上次成功同步后的双端快照（三路合并的 base，见 §4.7）；`last_compare` = 最近一次“比较”的缓存结果（**不落盘也行，落盘为的是重开程序秒开**）；`history` 保留最近 N 轮（默认 20，可配置），超出滚动丢弃；`versions` 只存元数据，文件本体在版本目录（PRD §4.5）。
- 体积估算：约 200–300 字节/条目 → 1 万文件 ≈ 2–3 MB；> 5 万条目建议切 SQLite（或 gzip 压缩 JSON，读取时解压）。
- 校验：文件末尾 `"checksum": "sha256:<body 的 sha256>"`（或旁挂 `.sha256`），加载时校验，坏则回退 `.bak`。

#### 5.5.3 写入时序与一致性

1. 同步开始：读主副本 → 校验 checksum → 读本地镜像 → 取两者中 `run_counter` 更大且校验通过者为 `base`。若两者 `pair_id` 不一致（Zip 或 Left 被换）→ 视为首次，禁止自动删除。
2. 同步执行中**不修改** base；操作列表在内存中生成。
3. 同步全部成功（zip 已原子替换 + 所有本地写入完成）→ 才更新 base / run_counter / last_sync / history / versions。
4. 写入方式：写 `<file>.tmp` → `fsync` → 重命名覆盖；旧版改名 `<file>.bak`。每个副本独立写；先写主副本（随盘走），再写本地镜像。
5. 同步失败/取消：丢弃内存中的新 base，状态库保持旧值（与 zip 的旧状态一致），下次比较自然重算出待办。
6. 比较（Compare）成功后立即写 `last_compare`（仅缓存，不影响 base）。
7. 多机并发：同步前检查 `<zip>.szr_lock`（PID/主机/时间/令牌），有活动锁则拒绝；U 盘被拔或锁过期（> 24h 或主机名不同且令牌校验失败）可手动清除。

#### 5.5.4 缓存失效判断（何时不能直接用上次比较结果）

- `left_root_mtime_ns` 与 `zip_mtime_ns/size` 都与 `last_compare.signature` 相同 → 可直接展示缓存（标“缓存”）；否则重新扫描。
- 更稳妥：扫描时对 left 生成目录指纹（各子目录 mtime 的哈希），对 zip 用 (size, mtime, 中央目录 CRC)；任一变化即重算。
- 任何写入操作后必须失效并重算。

#### 5.5.5 schema 迁移
- 读到旧 `schema` 时执行迁移函数（v1→v2…），迁移前先复制一份 `<file>.pre_v2.bak`；无法识别的高版本 schema → 拒绝加载并提示升级程序，不回退为“首次同步”以免误删。

## 6. 非功能需求

- **安全**：仅绑定 127.0.0.1；路径校验防 zip 越界（zip-slip）；对 zip 条目名中的 `..`、绝对路径、盘符、NUL 字节进行拦截；临时文件与锁文件带唯一标识。
- **可靠性**：断电/拔出 U 盘测试；原 zip 不被就地修改；写后校验；数据库损坏时候选回退到“安全模式”（禁止删除）。
- **性能目标**：10,000 条目比较 ≤ 2s（time+size 模式，不含 CRC）；内容比较按本地读取速度上限并行；未变更条目 raw copy，避免重新压缩；UI 列表支持 5 万行虚拟滚动。
- **可移植性**：核心库不依赖 Win32 专属 API（盘符枚举、回收站为平台适配层）；无 Docker/外部服务。
- **日志**：每次同步生成日志（时间、同步对、每条操作结果、错误详情），保存在 `%LOCALAPPDATA%\sync_zip_rust\logs\` 或便携目录 `logs\`。
- **可访问性/界面**：键盘快捷键（F5 比较、F9 同步、Ctrl+F 过滤、Del 取消选中行）；高 DPI 支持；中文 UI。

---

## 7. 验收标准（可测）

1. 空 zip ↔ 本地文件夹镜像同步后，zip 内容与本地文件集合一致（路径、大小、CRC32、mtime 在容差内一致），再次比较全部为 Equal。
2. 修改本地文件后镜像同步，zip 条目更新且未变更条目保持原始压缩数据（CRC 与时间戳不变，可用字节级校验）；本地删除文件后镜像同步，zip 条目被删除。
3. 双向模式：`zip → 本地` 的新增、修改、删除能正确反向同步；两侧同时修改同一文件被识别为 Conflict，默认不覆盖且摘要列出。
4. 更新模式不删除 zip 中右侧多余的条目。
5. 按内容比较：大小相同但内容不同的文件被识别为不同；zip 侧直接使用中央目录 CRC 判定。
6. 过滤：`*.tmp` 被排除；`\SubFolder\` 排除整个目录及其子目录。
7. 版本管理：覆盖/删除的文件进入版本文件夹，命名符合 `timestamp_file` 规则。
8. 异常安全：同步中模拟 U 盘移除/进程被杀，原 zip 仍可打开且数据完整；重启后能检测并清理临时文件或恢复备份。
9. 中文文件名：创建含中文名的本地文件同步到 zip 后，用 Windows 资源管理器与 7-Zip 打开均正确显示；读取 GBK 旧 zip 时中文名不乱码。
10. 批量任务：CLI `--batch` 静默执行返回码正确；`--compare` 返回 0/1/2。
11. UI：主窗口、设置、进度和摘要的流程可完整走通，界面与上述布局一致。

### 测试策略

- 单元测试：filter、compare 矩阵、decision 矩阵、路径规范化/zip-slip、时间容差、版本命名。
- 集成测试：在临时目录构造 zip 夹具（含空目录、GBK 名、Store/Deflate、重复运行、删除、冲突、损坏中央目录），验证原子替换与恢复；用假“U 盘目录”模拟盘符（路径即目录）与移除（重命名目录模拟断开）做端到端。
- UI 冒烟：启动 exe 监听随机端口，HTTP 请求渲染主页面与关键 API，检查核心 JSON 字段（对齐 files_browser 的验证方式，不依赖浏览器自动化）。
- 手工验收：真实 U 盘、Windows 资源管理器/7-Zip 打开结果互检。

---

## 8. 里程碑

| 阶段 | 内容 | 交付 |
|------|------|------|
| M0 环境 | 创建 Cargo 项目（edition 2021，对齐 files_browser），最小 HTTP 单二进制 + 启动 bat，`cargo build --release` 通过 | 可运行骨架、README |
| M1 只读对比 | ZipFs 读取、LocalFs 遍历、time+size 比较、树形表格 UI、盘符选择 | 可浏览并对比，不写 zip |
| M2 单向写入 | Mirror/Update、临时 zip + raw copy + 原子替换、进度/摘要、锁、预检 | 镜像/更新可用 |
| M3 双向与数据库 | sync.db、删除检测、冲突检测与选择、移动检测 | Two way 可用 |
| M4 选项完备 | 内容比较(CRC)、过滤器、版本管理、错误处理、ZIP 选项、编码兼容 | FreeFileSync 同类选项齐全 |
| M5 自动化 | 批量任务/CLI、配置保存加载、实时监视/U 盘插入触发、计划任务示例 | 可无人值守 |
| M6 加固 | 崩溃恢复、长路径、大 zip/Zip64、性能优化、测试覆盖、文档 | v1.0 |

---

## 9. 风险与开放问题

| 风险/问题 | 应对 |
|-----------|------|
| zip 每次写入需重写整个归档，大归档耗时长、U 盘 IO 大 | raw copy 未变更条目；预检空间与时间提示；进度可取消；后续评估分卷/增量格式（非 zip 标准，暂不做） |
| FAT32 4GB 单文件上限 | 写前预检并报错；提示用户改用 exFAT/NTFS 或拆分归档口径 |
| zip 时间精度 2 秒 + 时区差异导致误判更新 | 默认 2s 容差；写入统一本地/UTC 策略；内容比较兜底 |
| 中文文件名编码 | UTF-8 优先、GBK 回退读取；写入 UTF-8 bit 11；测试真实 Windows 压缩包 |
| U 盘异常拔出 | 临时文件 + 原子替换 + 备份恢复；写前锁定；完成后提示安全弹出 |
| 双向模式数据库丢失 | 无数据库时才允许“基线同步”，禁止自动删除；显式提示 |
| 打开已加密 zip | 检测加密标志，明确报错且不写入 |
| 前端 UI 细节与 FFS 类似但为自研 | M1 先交付可用布局，逐阶段完善（设置对话框、快捷键、颜色图例） |
