# sync_zip_rust

本地文件夹 ⇄ U 盘 ZIP 归档 双向同步工具（Rust，参考 FreeFileSync 的同步选项与界面）。

- 把 **左侧本地文件夹** 和 **右侧 U 盘 zip 文件** 当作一对同步对象
- 双向（Two way）/ 镜像（Mirror）/ 更新（Update）
- 三路合并（sidecar 状态库）+ 移动/重命名检测，移动条目用 `raw_copy_file_rename` 复制已压缩字节，**不重新压缩**
- 本地文件夹索引（目录 mtime 签名缓存 `.sync_zip_rust/index.json`），重复比较秒开
- 针对 U 盘优化 zip 布局（可移动磁盘默认 Store 不压缩，可用 `--settings` 关闭）
- 版本保留（`.sync_zip_rust_versions/run-NNNN/`）
- 单 exe + 内嵌 Web UI（默认 http://127.0.0.1:8900）

## 用法

```
sync_zip_rust [--port 8900] [--no-open]             启动 Web UI（默认端口 8900）
sync_zip_rust --compare <left_dir> <right_zip> [--json]
sync_zip_rust --sync    <left_dir> <right_zip> [--variant two_way|mirror|update] [--compare-variant time_size|content|size] [--versioning]
sync_zip_rust --drives                              列出磁盘/U盘
```

## 构建

```
cargo build --release
# 产物 target\release\sync_zip_rust.exe
```
（如网络受限需要代理：`set HTTP_PROXY=http://127.0.0.1:7777`）

## 目录结构

```
src/
  main.rs       CLI / 入口
  server.rs     std::net 轻量 HTTP 服务 + 嵌入式前端资源
  model.rs      数据模型与设置
  index.rs      本地文件夹索引与缓存
  zipfs.rs      zip 只读视图（中央目录解析）
  filter.rs     包含/排除通配符过滤
  compare.rs    比较引擎（三路合并 + 移动检测）
  sync.rs       同步引擎（重建 zip + 解压回本地 + 状态库更新）
  state.rs      sidecar 状态库（schema sync_zip_rust.state/1）
  usb.rs        磁盘/U 盘检测与优化提示
  timeutil.rs   Unix ↔ DOS 时间 ↔ 本地时间
  filter.rs
web/
  index.html app.js app.css
docs: PRD.md  RESEARCH_zip_sync.md
```

## 状态库

- `<zip>.szr_state.json`（随 U 盘移动的主副本）
- `<left>/.sync_zip_rust/state.json`（本地镜像）
- `<left>/.sync_zip_rust/index.json`（本地文件夹索引缓存）

详见 PRD.md §5.5。
