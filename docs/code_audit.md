# sync_zip_rust 代码评审：PRD §4 / §7 逐条核对

评审对象：D:\open_claw_agent\sync_zip_rust （源码 src/*.rs 共约 1700 行，web/ 前端 3 文件）
PRD：PRD.md（2026-12-16 草案）
评审方式：只读源码审查 + 使用仓库内已编译 exe 在临时目录做行为探测（未修改任何项目文件）
重要前置发现：评审时 git 工作区不干净——HEAD(8ea4880, 12:12) 之后 src/compare.rs、filter.rs、index.rs、main.rs、state.rs、sync.rs 有未提交改动(12:29~12:30)；target/release/sync_zip_rust.exe 构建于 12:12，target2/release 的是 12-17 13:42 的旧版。以下源码行号指向当前工作区文件；行为测试使用 target/release 的新 exe（含 main.rs 的 --batch 等改动），个别只读探测用 target2 的旧 exe 已注明。

---

## 一、PRD §7 验收标准逐条

### §7.1 空 zip ↔ 本地文件夹镜像同步后 zip 内容与本地一致（路径/大小/CRC/mtime 容差内一致），再次比较全部 Equal

状态：OK（源码 + 实测）

证据：
- 实测（target/release exe，revprobe4）：mirror 同步空 zip ← 本地 {a.txt, d/b.txt}，zip 条目 `['a.txt','d/b.txt']`，二次 compare `total=2 equal=2 only_left=0 only_right=0 left_newer=0 right_newer=0 conflict=0`。
- 写入路径 sync.rs:233-296（重建 zip），时间用 `zip_datetime(mtime)` sync.rs:17-21,280；mtime 回写 `timeutil::set_mtime` sync.rs:157。
- 容差默认 2s：model.rs:58 `time_tolerance_secs: 2`；比较判定 compare.rs:58-61。

建议：无阻断；可在 e2e 中补一条断言核 zip 条目 CRC32 与本地 crc32_file 一致（当前只核了 compare 结果）。

---

### §7.2 修改本地文件后镜像同步，zip 条目更新且未变更条目保持原始压缩数据（CRC/时间戳不变，字节级校验）；本地删除→zip 删除

状态：OK（核心由 raw_copy 保证，已实测）

证据：
- 未变更条目 raw copy：sync.rs:257-272 `by_index_raw` + `zw.raw_copy_file(zf)`（sync.rs:269）；变更条目从本地重写 sync.rs:275-290。
- 实测（revprobe revprobe 第26轮，target2 exe 与源码同路径逻辑）：改 a.txt 后 mirror 同步，未变更 b.txt 的原始压缩字节 segment 比对 `identical: True CRC same: True time same: True method same: True`；a.txt 内容已更新。
- 本地删除→zip 删除：实测 revprobe16 mirror 删除 b.txt 后 zip 条目 `['a.txt']`；逻辑 compare.rs:106-127（Mirror: DeleteRight）+ sync.rs:102,236。

风险（不是缺失）：mirror 情况下 compare.rs:98 对 (Some(l), None)+base 时 Mirror/Update 均 `CopyL2R`（把右侧缺失当重新复制），而 (None,Some) 时 Mirror 才 DeleteRight——与 PRD「Mirror 右侧多余条目删除」一致，但与普通镜像直觉有细微差异（右侧缺失而左侧在 → 重拷，合理）。

建议：增加 e2e 夹具固化「未变更条目 raw 字节一致」。

---

### §7.3 双向模式：zip→本地的新增/修改/删除正确反向同步；两侧同时改同文件被识别为 Conflict，默认不覆盖且摘要列出

状态：风险（主行为 OK，冲突「摘要列出」与逐行决策/保留双方缺失）

证据：
- 反向同步实测（revprobe16）：zip 侧改 a.txt、删 c.txt、加 d.txt 后 compare 输出 `RightNewer/CopyR2L a.txt`、`OnlyLeft/DeleteLeft c.txt`、`OnlyRight/CopyR2L d.txt`，sync 后本地 `a.txt` 内容 `A2-longer`，c.txt 已删除，d.txt 已落盘。
- 冲突识别：compare.rs:72-85（base 存在且 l_chg && r_chg → Conflict）；实测（revprobe3）内容改后出现 `Conflict/Conflict a.txt 两侧均有变化`。
- 冲突默认策略 Skip → Action::Conflict（compare.rs:279-285），sync 时 Action::Conflict 只计数不写（sync.rs:118）。
- 问题 1：「保留双方（`conflict_<时间戳>_<文件名>`）」未实现——`ConflictPolicy::KeepBoth => Action::Conflict`（compare.rs:283），与 Skip 完全相同。
- 问题 2：摘要「列出」冲突不足——SyncSummary 有 `conflicts_skipped`（model.rs:146），但前端摘要行 app.js:217 拼接了 copied/deleted/renamed/versioned/elapsed，唯独没有 conflicts_skipped；后端返回 JSON 有此字段。
- 问题 3：ConflictPolicy::PreferLeft/PreferRight 虽映射为 CopyL2R/CopyR2L（compare.rs:281-282），但 sync 更新 base 时用 `conflict_paths` 过滤（sync.rs:323-332）只排除了 action==Conflict 的行，Prefer 的行会正常进 base；逻辑自洽，但 UI 无逐行改选动作能力。

建议：实现 KeepBoth（判断冲突时生成重命名目标，或 sync 阶段复制两份）；在 app.js 摘要/状态栏显示 `conflicts_skipped` 并在表格中高亮未解决冲突。

---

### §7.4 更新模式不删除 zip 中右侧多余的条目

状态：OK

证据：compare.rs:110 `SyncVariant::Update => Action::None` + note「更新模式：右侧多余条目保持不动」（compare.rs:113,123）；compare.rs:273-274 Update 只在左新时 CopyL2R。
实测（revprobe13）：zip 有 extra.txt，左有 new.txt，update compare 输出 `OnlyRight/None extra.txt 更新模式：仅右侧存在，保持不动`；sync 后 zip 条目 `['extra.txt','new.txt']`，左侧不含 extra.txt。

建议：无。

---

### §7.5 按内容比较：大小相同但内容不同识别为不同；zip 侧用中央目录 CRC32 判定

状态：OK（源码），风险（分类口径、并行性）

证据：
- compare.rs:62-67 Content 变体：`l_size != r_size → false`；否则本地 `crc32_file`（index.rs:57 起）对比 `z.crc32`（zipfs.rs:60 `file.crc32()`，来自中央目录）。
- 风险 1：PRD §3.3 列出的 `DiffContent` / `DiffSize` 分类未实现——model.rs:82 Category 枚举只有 `Equal, OnlyLeft, OnlyRight, LeftNewer, RightNewer, Conflict, MovedLeftToRight, MovedRightToLeft, TypeMismatch`，全仓 grep 无 DiffContent/DiffSize；内容不同会被归到 LeftNewer/RightNewer/Conflict。另 `TypeMismatch` 定义了但从未被构造（grep 仅 model.rs:82 与 compare.rs:241 计数），是死枚举。
- 风险 2：PRD §4.2 说「本地文件需流式计算 CRC32（并行）」，实现是单线程，无并行（无 rayon，Cargo.toml 依赖仅 zip/flate2/serde/serde_json/walkdir/crc32fast）。
- 风险 3：`--compare` 走 Content 时 CRC 仅对大小相同且需要比较的行计算，对 Equal 判定前先比 size，合理。

建议：补齐 DiffContent/DiffSize 或修 PRD 口径；内容比较按行并行（std::thread 或 rayon）以满足 10k 条目性能目标。

---

### §7.6 过滤：`*.tmp` 被排除；`\SubFolder\` 排除整个目录及其子目录

状态：风险（两种模式口径不一致；大小写敏感；默认排除缺失）

证据：
- 目录模式已实现（当前工作区源码 filter.rs:33-56，`p.ends_with('/')` → 前缀/组件级匹配），并有单测 filter.rs:97-103；实测 revprobe13 通过 HTTP /api/compare 传 exclude=`["\\SubFolder\\"]` 时输出只剩 `Docs/d.txt`（SubFolder 整树被排除）。
- 但大小写敏感：实测 revprobe14 exclude=`["*.tmp"]` 时 `B.TMP` 仍出现在结果里（glob_match 直接按字符比，filter.rs:27 `t[0] == c`），PRD §4.3 明确「大小写不敏感」。
- 默认排除缺失：PRD §4.3 要求默认排除 `*.tmp`、`~$*`、`.DS_Store`、`Thumbs.db`、`desktop.ini` 及数据库/锁/临时文件；model.rs:22 `FilterSettings::default()` 是空 vec。实测 revprobe14 exclude=[] 时 `.DS_Store`、`Thumbs.db`、`desktop.ini`、`~$doc.docx` 全部进入比较结果。
- 分隔符：PRD §4.3 写「`|` 或换行分隔多条」；前端 app.js:11-12 只按 `/[;\n]/` 分割，不支持 `|`（批量 CLI 的 main.rs:75 支持 `|`）。UI 输入 `*.tmp|*.bak` 会被当成一个含 `|` 的模式，导致过滤失效。
- 被排除目录「扫描时不深入」未实现：index.rs:130-150 scan 遍历整棵树，过滤只在 compare.rs:42,53 之后生效，性能项未达标。

建议：glob_match 与目录模式统一 to_lowercase；默认 exclude 填 PRD 列表；前端加 `|` 分隔；在 index scan 的 filter_entry 中提前剪枝被排除目录。

---

### §7.7 版本管理：覆盖/删除的文件进入版本文件夹，命名符合 `timestamp_file` 规则

状态：风险（单一命名、选项与入口不全、zip 旧条目版本内容待复核）

证据：
- 实现：state.rs:148-154 version_dir=`left/.sync_zip_rust_versions/run-NNNN`，state.rs:172 起 version_ts_path；sync.rs:140/172/211 调用，产出形如 `.sync_zip_rust_versions/run-0002/v.20261218_123322.txt`（实测 revprobe13 `versioned:1`，文件确实生成）。
- 风险 1：PRD §4.5.3 的 Replace / Time stamp [File] / Time stamp [Folder] 三种命名与 UI 选择均未实现，只有时间戳插入文件名一种；PRD §7.7 的 `timestamp_file` 规则没有可对照的规范定义（PRD 内 grep 只有这一处）。
- 风险 2：版本文件夹路径固定本地（state.rs:149），PRD 说是默认本地但可配置；未见配置项。
- 风险 3：早期探测（target2 旧 exe，revprobe8/7）出现过 `versioned:0` 且 zip 未更新、本地 V2 未进版本目录的现象，那属于旧 exe + 旧 index 缓存签名 bug；新 exe（revprobe13）已正常。建议以新 exe 重跑完整版本用例。
- 风险 4：versioning 只在 `s.versioning` 开启时作用；删除左侧（sync.rs:167-182）和 zip 侧覆盖（sync.rs:198-223）都会写版本，但未经「从旧 zip 读原条目内容」的逐条 CRC 校验（无验证原条目的 CRC）。

建议：实现三种命名模式 + 路径配置；把 revprobe13 的场景固化成 e2e 夹具，并核对版本文件内容等于旧版本内容（不是新内容）。

---

### §7.8 异常安全：同步中模拟 U 盘移除/进程被杀，原 zip 仍可打开且数据完整；重启后能检测并清理临时文件或恢复备份

状态：缺失（部分机制有，但无恢复/无 fsync/无预检/无锁/无校验）

证据：
- 有：临时文件 + 旧文件改名备份 + 失败回滚（sync.rs:245,301-311）；write_zip_backup 生成 `.bak`（sync.rs:298-300）。
- 缺 1：无 fsync / sync_all（全仓 grep `sync_all|fsync` 0 命中），PRD §4.5.5 要求「fsync 后重命名」，断电时可能出现 0 字节/截断新 zip。
- 缺 2：无启动/打开同步对时的崩溃恢复扫描（grep `recover|恢复备份|cleanup` 0 命中；sync.rs 没有清理遗留 `*.szr_new`、`*.szr_old`、`*.bak` 的逻辑）。临时文件命名也不是 PRD 要求的 `<name>.zip.szr_tmp_<pid>`（sync.rs:245 `.szr_new`，sync.rs:44/150 local 临时文件是 `with_extension("szr_tmp")`，无 pid；两次并发会互相覆盖）。
- 缺 3：无预检函数（grep `precheck|free|4GB|u32::MAX` 在 sync.rs 全为 False）：不检查 U 盘存在/可写、剩余空间 ≥ 预计×1.1+余量、FAT32 单文件 4GB 上限、待读本地文件可读。
- 缺 4：无锁文件（PRD §4.5.8 `sync_zip_rust.lock` 含 PID/主机/时间/令牌）。server.rs:18,95 只有进程内 `static SYNC_LOCK: Mutex<()>`，CLI（--sync/--batch）与另一个进程（或第二次启动的 exe）并发时互不排斥；`--batch` 也不拿这个锁。
- 缺 5：写完不校验临时 zip（PRD §4.5.4 重新打开元数据/条目数/CRC；grep `verify` 0 命中）。
- 缺 6：不支持取消（前端无 cancel 按钮/API；PRD §4.5.7「立即丢弃临时文件」）。

建议：加 fsync；加启动恢复扫描；临时文件名带 pid 与随机数；加预检（空间/4GB/可读）；加锁文件并在 CLI 同步入口也加锁；写后重开校验；加取消/暂停。

---

### §7.9 中文文件名：写 UTF-8 并置 bit 11；Windows/7-Zip 打开正确；读 GBK 旧 zip 不乱码

状态：风险（写侧 OK；读侧 GBK 回退缺失）

证据：
- 写侧 OK：实测 revprobe2 中文文件名同步，python zipfile 读到 `entry: 中文名.txt flag_bits=0x800 utf8bit= True mtime (2026,12,18,12,26,20)`，二次 compare equal=1。
- 读侧缺：zipfs.rs:49 `file.name()` 直接取 zip crate 解码后的名字，全仓 grep `gbk/GBK/from_encoding` 0 命中，无「flag bit 11 未置且非 UTF-8 时按 GBK/CP936 解码」逻辑（PRD §3.2/§4.4/§7.9 要求）。
- 佐证：用旧 target2 exe 对 GBK 文件名 zip（无 bit 11）compare，输出条目名是 `╓╨╬─.txt`（cp437 解出的乱码；console 编码也可能干扰，故只作为“无显式 GBK 处理”的佐证）。源码无降级分支即已足证。
- 另外 PRD §3.2 要求「不支持加密条目（flag bit 0）」检测，全仓 grep `encrypted/flag_bits` 0 命中，无加密 zip 检测。

建议：zipfs::read_zip_index 增加：如果 `file.name()` 不是 UTF-8 或 flag_bits 未置 0x800，用 `file.name_raw()` + encoding_rs/chardet 做 GBK 回退；读条目时若 flag_bits & 1 → 明确报错拒绝。

---

### §7.10 批量任务：CLI `--batch` 静默执行返回码正确；`--compare` 返回 0/1/2

状态：风险（功能有，但未提交、未覆盖、与 PRD 选项不符）

证据：
- `--compare` 退出码：main.rs:141-145 `differs → exit 1`，一致 `exit 0`，错误 `exit 2`；实测 revprobe11：A) compare 有差异 exit 1；E) equal exit 0；revprobe5 error 场景未复测但代码路径明确。
- `--batch`：main.rs:33-94 支持 `--batch <file> [--log <path>]`，读 `{pairs:[...]}` 或 `{pair:{...}}`，逐对 `run_sync`，rc=0 或 2；实测 revprobe11 D) batch rc 0 并打印 JSON 摘要；revprobe12 batch versioning rc 0。
- 风险 1：`--batch` 及相关改造只存在于未提交的工作区（`git show HEAD:src/main.rs` 不含 `--batch`，字节 grep 该 exe 中 `--batch` 也 False；HEAD 提交 8ea4880 为 12:12）。HEAD 状态下 `--batch` 不存在。
- 风险 2：PRD §4.6.4 要求的 `--minimized`、`--auto-close`、静默运行选项、忽略错误/遇错停止、`.szr_batch` 配置保存均未实现（grep `--minimized|--auto-close` 0 命中）。
- 风险 3：「静默执行」：batch 仍 println JSON 到 stdout（main.rs:92）且缺 `--log` 时无日志文件；PRD §6 要求每次同步写日志到 `%LOCALAPPDATA%\sync_zip_rust\logs\` 或 `logs\`，全仓无日志文件实现。

建议：把 main.rs 改动提交；补齐 --minimized/--auto-close 与 .szr_batch 解析语义；实现持久化日志。

---

### §7.11 UI：主窗口、设置、进度和摘要的流程能走通，界面与布局一致

状态：风险（基础流程可走通，布局/交互项大量缺失）

证据：
- 有：主窗口 index.html:9-61（比较/同步/设置按钮、左侧/右侧输入、变体/比较方式/过滤/版本管理、统计栏、表格、图例、状态栏）；设置对话框 index.html:62-74（压缩方式、U盘优化、空目录、.bak、冲突策略、时间容差）；进度对话框 index.html:75-82；确认对话框 index.html:83-92；app.js:74-87 doCompare、app.js:178-222 doSync（确认→开进度→轮询 /api/progress→摘要→自动重比较）；F5/F9 快捷键 app.js:229。
- 缺（对照 PRD §4.6.1）：无菜单栏（文件/操作/工具/帮助）；无多同步对列表与 ＋同步对/切换；无「浏览…」文件对话框（/api/browse 在 app.js 中 0 引用，且无按钮；不过 server.rs:103 有 /api/browse）；无树形展开/折叠/列排序/全选反选/右键菜单；无每行复选框与逐行改动作；无「打开日志」「打开目标文件夹」；无同步前「写前预览」独立步骤（仅确认框文本）。
- 缺（§4.6.2）：设置无 Detect Moved Files 开关、无自定义规则表、无版本管理选项卡（Replace/时间戳模式/保留天数）、无 ZIP 压缩级别（app.js:16 `level: null`）、无中文编码选项、无错误处理/重试/并行数/复制后校验。
- 缺（§4.6.3）：进度无瞬时速度、无剩余时间、无暂停/继续/取消、无当前文件名→方向、无打开日志。
- 缺（§4.6.4）：无 `.szr.json` 配置保存/加载；无实时同步/U 盘插入自动触发；U 盘未连接时无「未连接」提示与按钮禁用（app.js 无检测逻辑，只 loadDrives 填 datalist）。
- 风险：checkbox`versioning` 在设置对话框外的主区（index.html:41），而 zipCompression/usbOptimize 等在主区外设置里，布局与 PRD 不符属次要。
- 风险：renderRows 无虚拟滚动（app.js:51-65 一次性 innerHTML），5 万行会卡（PRD §6 性能）。

建议：按 §4.6 逐项补齐，优先逐行动作选择、多同步对、.szr.json 保存/加载、进度取消。

---

## 二、PRD §4 功能需求逐条

### §4.1 同步变体（Two way / Mirror / Update / Custom）+ Detect Moved Files + 首同步不移动检测 + 双向删除保护

状态：风险（3 变体 OK；Custom 无实现；移动检测无开关；指纹歧义处理缺失；删除保护部分 OK）

证据：
- Two way / Mirror / Update：compare.rs:95-128,270-276 均有分支；实测（revprobe13/16）Update/Mirror/TwoWay 行为符合要求（见 §7.3/§7.4）。
- Custom：main.rs:109 可解析 `custom`，但 compare.rs 中没有任何 `SyncVariant::Custom` 分支（grep `Custom` 仅 model.rs:5 与 main.rs:47/109 两处，compare.rs 0 命中），实际落到 `_ =>` 等同 TwoWay；无「按分类/变更类型指定动作」的自定义规则表；UI 变体下拉只有 two_way/mirror/update（index.html:26-30）。
- Detect Moved Files：compare.rs:140-230 实现 (size,crc) 指纹匹配，且需要 base 存在（`be`）才触发（compare.rs:148,161,187,192）；首同步无 base 不触发，符合 PRD §4.1。但无「Detect Moved Files」开关配置（PairSettings 无该字段，model.rs:44-55），无法关闭。
- 移动检测风险：left_candidates/right_candidates 用 `BTreeMap<(u64,u32), String>` insert（compare.rs:155-166,180-197），同指纹多个候选时后者覆盖前者，未做「歧义则按删除+新建回退」的判定（PRD §4.7）；zip 侧新文件 `new_in_right` 同样覆盖；且移动检测无条件先于 move 结果改写 rows 的 category/action（compare.rs:206-230），未校验「仅发生一次路径变化」中的歧义场景；目录移动/重命名未处理（PRD §4.7 要求批量前缀处理）。
- 双向删除保护：无 base 时 (Some(l), None)→CopyL2R、(None, Some(z))→CopyR2L（compare.rs:101-104,118-127），不会误删，符合「禁止自动删除」；但 pair_id 不匹配时 `state::load` 直接返回 None（state.rs:116-124），无「显式提示用户先做基线同步」提示（PRD §4.1/§4.5.3）。另 state 保存带 `.json.bak` 但 load 不读 .bak（state.rs:141 vs 105-110），损坏时无回退。

建议：补 Custom 动作规则；把 Detect Moved Files 做成开关；指纹歧义时不匹配；目录移动；state 加载加校验/回退与显式提示。

### §4.2 比较方式（TimeSize 默认容差 2s / Content CRC32 / Size）+ 只读比较

状态：OK（主功能），风险（并行、只读语义）

证据：model.rs:9 附近 CompareVariant；compare.rs:59-68 三种判定；model.rs:58 tol 默认 2；读取 zip 用 `by_index_raw`（zipfs.rs:48）只读中央目录；crc32_file（index.rs:57）。
- 风险：Content 模式本地 CRC 串行（PRD 要求并行）；`compare` 会写 `.sync_zip_rust/index.json` 缓存（index.rs:120-125），虽不写 zip，但「比较必须只读」的字面要求下算灰色地带（属索引缓存，非同步资产，可接受但应文档化）。

建议：并行 CRC；在 PRD 中明确索引缓存属比较副作用豁免。

### §4.3 过滤器（语法 `*` `?` `|`/换行分隔、大小写不敏感；示例 `\SubFolder\`；默认排除；每对独立设置；实时预览校验；排除目录不深入）

状态：风险（见 §7.6）

证据（补充）：
- 每对独立设置：PairSettings.filter（model.rs:50），Web 端每次请求都带 settings（app.js:4-23,80/200），OK。
- 实时预览/规则校验：UI 无（index.html:39-40 仅两个 input，无预览/校验）。
- 其余见 §7.6：大小写敏感（filter.rs:27）；默认排除空（model.rs:22）；UI 不认 `|`（app.js:11）；扫描不剪枝（index.rs:130）。

建议：同 §7.6。

### §4.4 Zip 写入设置（Deflate/Store 自动；压缩级别 0-9 默认 6 可配置；中文 UTF-8 bit11；Zip64；保留 mtime + 可选 0x5455；空目录保留/可配置忽略；不保留 ACL/ADS）

状态：风险（多项默认值与可配置项不符）

证据：
- 压缩方式：method_for sync.rs:30-40：非法→ auto；removable && usb_optimize → Stored；compressed_ext 贴图/文档扩展 → Stored；否则 Deflated。OK。
- 压缩级别：model.rs:34 `level: Option<i32>`，sync.rs:281 只在 Some 时设置；app.js:16 固定 `level: null`，UI 无输入 → 「可配置」缺失；默认 None（zip crate 默认 6，PRD 默认 6 大致一致）。
- 中文 UTF-8 bit11：实测 OK（见 §7.9）。
- Zip64：依赖 zip 9.9.0 自动（Cargo.toml），未显式配置，符合「自动启用」；但无 4GB 预检（见 §4.5）。
- 时间戳：DOS 时间（sync.rs:17-21,280），未写 0x5455 扩展（grep `0x5455|lmt|ExtendedTimestamp` 0 命中）——PRD 是「可选」。
- 空目录：model.rs:38 `keep_empty_dirs: false` 默认（PRD §4.4 写「保留（写目录条目）+ 可配置忽略」→默认应为保留）；compare.rs:41 在 keep_empty_dirs 为 false 时直接 continue，空目录不参与比较/不写入；sync.rs:291-294 写目录条目 `format!("{}/", ...)`。
- ACL/ADS：不保留，符合。

建议：UI 加压缩级别；默认 keep_empty_dirs 改为 true 或与 PRD 统一口径；若要完整时间戳策略，写入 UTC 扩展字段。

### §4.5 同步执行与安全（预检 / 计划预览 / 临时归档 / 校验 / 原子替换 / 崩溃恢复 / 取消 / 锁文件 / 反向写本地 / 删除处理 / 冲突处理）

状态：缺失（预检、写后校验、崩溃恢复、锁文件、取消、保留双方均缺；原子替换与 raw copy 有）

证据：
- 1 预检：缺（sync.rs 无 free/4GB/可读检查；grep 同上）。
- 2 计划生成：compare 结果表格 + 确认对话框（app.js:182-183, 91-123）算部分满足；但没有「有序操作列表」独立对象，sync 内部自行按固定顺序执行（解压→本地删/改→版本→重建 zip，sync.rs:125-313），且 UI 不展示操作顺序或总数。
- 3 写临时归档：sync.rs:245 `.szr_new`（非 `.szr_tmp_<pid>`）；raw copy 未变更 ✓（sync.rs:269），raw rename ✓（sync.rs:263）；新增/更新流式写 ✓（sync.rs:275-290）；删除跳过 ✓（sync.rs:236,266）。
- 4 校验：缺（无重开临时 zip 校验中央目录/条目数/CRC；无 VerifyCopiedFiles）。
- 5 原子替换：有两步改名 + 失败回滚（sync.rs:301-311）；缺 fsync；成功后立刻删 `.szr_old`（sync.rs:307）不影响数据，但 PRD「或在设置中保留备份」由 write_zip_backup 单独实现 ✓（sync.rs:298-300）。
- 6 崩溃恢复：缺（无启动扫描 `*.szr_new|*.szr_old|*.bak`；无提示恢复/清理）。
- 7 取消/出错：出错会返回 Err 但不删除 `.szr_new`（sync.rs:252-296 中途 return 不清理临时文件）；无取消；无「忽略错误/遇错停止/重试 N 次」选项。
- 8 锁文件：缺（仅 server 进程内 Mutex，server.rs:18,95；CLI 无锁）。
- 反向写本地：copy_file_to_local sync.rs:42-52 用 `to.with_extension("szr_tmp")` + rename ✓，但同样无 fsync、无 pid 唯一名；且 `with_extension` 会把 `a.txt` 变 `a.szr_tmp`，同目录同名不同扩展文件（a.txt 与 a.md）并发时可能撞名（单线程下不撞，但非原子命名）。
- 删除处理（回收站/版本/永久）：只实现 versioning 布尔开关（model.rs:52），无回收站、无永久删除选项区分、无 UI 选择。
- 冲突处理：见 §7.3（KeepBoth 缺失）。
- 另：PRD §4.5 要求「在 zip 同目录写临时归档」——实现满足（right_zip 同目录）。

建议：优先补 fsync、写后重开校验、崩溃恢复扫描、锁文件、预检空间/4GB、临时文件清理与取消；修正临时文件命名为带 pid 的唯一名。

### §4.6 界面设计（主窗口 / 设置选项卡 / 进度窗口 / 批量与实时）

状态：缺失（仅实现最小流程，见 §7.11）

证据：见 §7.11；另补：
- 「设置」按钮打开对话框（app.js:226），但 dialog 是 `form method="dialog"`，点「确定」只关闭不显式保存任何东西（settings 每次实时从 DOM 读，app.js:4-23），无 `.szr.json` 保存（PRD §4.6.4）。
- 表格列：index.html:49-50 有 相对路径/左大小/左时间/ZIP大小/ZIP时间/建议动作/说明，缺颜色图例在行内的色块（css 有 class 配色），基本对齐。
- 状态栏：index.html:60，app.js:86/220 更新。

建议：按 §4.6 补齐；至少加逐行选择/确认、多对、配置保存、取消。

### §4.6.4 批量任务与实时同步（.szr.json / .szr_batch / CLI 选项 / 实时同步 / U盘未连接提示）

状态：缺失（CLI --batch 有，配置与实时无）

证据：`--batch` main.rs:33-94；`--log` main.rs:40；缺 `--minimized`、`--auto-close`（grep 0）；无 `.szr.json`/`.szr_batch` 读写（全仓 grep `szr.json|szr_batch|batch` 只在 main.rs:33 等少数，无保存逻辑）；无文件监视/U 盘插入触发（无 notify 依赖，Cargo.toml 只有 6 个依赖）；U 盘未连接状态：前端无检测（app.js 里无 drive 检查，只有 datalist），server /api/drives 仅枚举（usb.rs:46）。

建议：实现配置序列化与 CLI 选项；前端加「未连接」检测与按钮禁用。

### §4.7 同步状态库与移动检测（三路合并；sidecar 路径与 schema；字段；两份不一致时以校验通过且 run 大者；迁移）

状态：风险（路径命名与 PRD 不一致；无校验；字段不全；last_compare 未写；迁移缺失）

证据：
- 路径：实现主副本 `<right_zip>.szr_state.json`、镜像 `<left>/.sync_zip_rust/state.json`（state.rs:99-102）；PRD §4.7 写 `<name>.zip.szr.json` 与 `.sync_zip_rust/db.json`（README 也写 state.json，PRD 与 README 自相矛盾）。差异需统一。
- 三路判定：compare.rs:72-92（base 存在：仅左变/仅右变/两侧变/两侧同变收敛→equal 分支已覆盖「两侧新值相同」因为 equal 判断在前 compare.rs:69）；base 缺失：compare.rs:86-92 按 mtime 判 LeftNewer/RightNewer/Conflict，符合。
- 字段：BaseEntry 在 state.rs（约 40-60 行）只存 size/mtime/crc32/zip_crc/zip_csize/state，无 `zip_offset`、`zip_method`、`file_id`、`hash`、`last_sync_run`（PRD §5.5 schema 有）；无 blake3 依赖（Cargo.toml）。
- 校验/回退：state.rs:105-110 `read_one` 仅 `st.schema != SCHEMA → None`，无 sha256/checksum，无 `.bak` 回退（save 写了 `.json.bak`，state.rs:141，但 load 的候选只有 main 与 mirror，state.rs:113-115；且路径 `main.with_extension("json.bak")` 会得到 `.szr_state.json.bak`? `with_extension("json.bak")` 把扩展名替换为 `json.bak`，实际为 `x.zip.szr_state.json.bak`，可以，但无用）。
- last_compare：State 有字段（state.rs:83），全仓 grep 只在结构体出现，无赋值 → 从未更新。
- schema 迁移：state.rs:108 只判断不等即 None，无迁移函数（PRD §5.5.5）。
- 历史与版本记录：history 上限 20（sync.rs:357），versions 字段 `Vec<VersionRec>` 从未 push（grep `versions.push` 0 命中）→ versions 永远空。
- 目录移动：未实现。
- 另：`pair_id` 用 crc32 of lowercase paths（state.rs:93-97），碰撞极低可接受；两份不一致时取 `run_counter >=` 者（state.rs:120）没有校验约束（无 checksum）。

建议：统一 PRD/README 路径命名；实现 checksum + .bak 回退；补 base 字段与 last_compare/versions 记录；实现迁移。

### §4.8 归档布局与写放大（rebuild 默认；append_with_compact P1；分片 P2；空间预检；写放大基准）

状态：风险（rebuild 有；预检缺；append/compact 未实现（P1 可选，可标缺失）；基准未测）

证据：
- rebuild：sync.rs:225-313 每次重建，raw copy 未变更（sync.rs:269），新增流式（sync.rs:275-290）。实测 raw 字节一致（§7.2）。
- append_with_compact（P1 可选设置项）：无（无 compact 操作，grep `compact` 0 命中）。
- space preflight：缺（sync.rs 无 free 检查）。
- 写放大基准（1000 小文件移动不得重压缩）：moved 走 `raw_copy_file_rename`（sync.rs:263），未压缩，符合；但未做性能基准测试。

建议：补空间预检；P1 可延后但需在 PRD 标状态；补写放大基准测试脚本。

---

## 三、PRD §6 非功能需求（与 §4/§7 安全、可靠性强相关）

- 安全（仅绑 127.0.0.1；zip-slip 拦截）：**缺失（严重）**。绑定 127.0.0.1 OK（server.rs:21 `format!("127.0.0.1:{}", port)`）。zip-slip 未拦截：实测 revprobe11 E) 构造含 `../escaped_rev.txt` 的 zip，sync 到空左目录后 `escaped exists: True`（文件被写到 left 上一级目录），rc=0。根因：zipfs.rs norm()（zipfs.rs:32-36）只做斜杠替换和首尾斜杠裁剪，未过滤 `..`/盘符/NUL；index.rs join_rel()（index.rs:34-40）直接 `p.push(comp)`，无 `..`/绝对路径组件校验；sync.rs:137 `join_rel(left_dir, &rel)` 直接落盘。PRD §6 要求对 `.`、`..`、盘符、NUL 拦截。
- 可靠性（断电/U盘拔出；写后校验；DB 损坏安全模式）：缺失（无 fsync、无写后校验、DB 读失败直接当首次、无安全模式双确认）。证据同 §7.8、§4.7。
- 性能（10k 条目 ≤2s、内容比较并行、raw copy、5 万行虚拟滚动）：风险。无基准数据；内容比较无并行；前端 renderRows 无虚拟滚动（app.js:51-65）。
- 可移植性：OK（内核库未用 Win32 专属 API 的只有 usb.rs:6-13 cfg(windows) link kernel32，timeutil 也有 cfg(windows) 分支，其余 std）。
- 日志：缺失。无任何文件日志（无 logs/ 目录、无 LOCALAPPDATA 路径，grep `LOCALAPPDATA|logs` 0 命中）；只有 batch --log（main.rs:40,91）与 server_run.log 由外部重定向产生。
- 可访问性/快捷键：部分。F5/F9 有（app.js:229）；Ctrl+F 过滤、Del 取消选中行缺失；无高 DPI 处理；中文 UI 有。

---

## 四、测试与工程状态

- 单元测试：只有 1 个 `#[test]`（filter.rs:86-104）；PRD §测试策略要求的 filter/compare 矩阵/decision 矩阵/路径规范化+zip-slip/时间容差/版本命名 都没有；无 tests/ 目录（os.listdir 实测 tests 不存在，uitest/selftest 也不存在）。
- docs/acceptance_matrix.md 的 14 条 AC 全是空「状态」列（文件 19 行，状态列全空），且 docs/ 目录为未跟踪（git status ?? docs/）。
- 工作区未提交：git status 显示 M src/compare.rs M src/filter.rs M src/index.rs M src/main.rs M src/state.rs M src/sync.rs + ?? bak/ + ?? docs/；HEAD(8ea4880) 不含 --batch、目录过滤器、index 签名 F|size|mtime 修复、conflict base 保护等。评审发现的多个“已修复项”只在工作区，不在提交里。
- 已知旧版 bug（已被工作区修复，需注意回归）：target2 旧 exe 在同步后修改本地文件时，因 index.json signature 仅目录 mtime → 缓存未失效，compare 误报 equal（实测 revprobe8/10：改大 a.txt 后 compare equal=1，rows left_size 仍为旧值）；工作区 index.rs:89-91 已把文件 size+mtime_ns 写入 signature，target/release 新 exe 实测 revprobe11 C) 正确报 LeftNewer。但 target2/release exe 未重编译，仍带旧 bug，答辩/验收别用它。

---

## 五、风险优先级排序（建议修复顺序）

1. zip-slip（§6 安全，严重）：zipfs.rs norm + index.rs join_rel 加 `..`/绝对路径/NUL 拦截；补单测。
2. 无 fsync + 无崩溃恢复 + 无锁文件 + 无预检（§4.5 / §7.8）：数据安全主链路。
3. 过滤器大小写不敏感 + 默认排除 + `|` 分隔（§4.3 / §7.6）。
4. 冲突 KeepBoth 未实现 + 摘要不显示冲突数（§4.5 / §7.3）。
5. GBK 读 zip + 加密 zip 检测（§7.9 / §3.2）。
6. 状态库 checksum/.bak 回退 + last_compare/versions 未写（§4.7）。
7. UI 缺口（逐行动作、配置保存、取消、多对）（§4.6 / §7.11）。
8. 工程：提交工作区改动、重建 exe、补测试夹具（§7.10 / 测试策略）。
