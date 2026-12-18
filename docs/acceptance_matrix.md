# 验收用例矩阵（BA）
依据 PRD §7 验收标准 11 条 + §4.5 安全要求。

| 编号 | PRD 条款 | 可测断言 | 测试手段 | 状态 |
|---|---|---|---|---|
| AC1 | 7.1 空zip↔文件夹 mirror | zip 条目集合=本地集合, size/CRC/mtime 一致; 再次 compare 全 Equal | e2e_fixture + 真实数据 |  |
| AC2 | 7.2 修改后 mirror; 未变更条目原始压缩数据不变 | 仅变更条目 CRC 变; 未变更条目 raw 字节相同; 本地删除→zip 删除 | e2e_fixture |  |
| AC3 | 7.3 双向模式反向; 冲突默认不覆盖 | zip→本地 增/改/删传播; 双方修改→Conflict action=Conflict | e2e_fixture |  |
| AC4 | 7.4 update 不删右侧多余 | update 后 only_right 保留 | e2e_fixture |  |
| AC5 | 7.5 内容比较 | 同 size 不同内容→非 Equal; zip 用 CRC | e2e_fixture |  |
| AC6 | 7.6 过滤器 | *.tmp 排除; \SubFolder\ 排除子树 | e2e_fixture |  |
| AC7 | 7.7 版本管理 | 覆盖/删除文件进入 .sync_zip_rust_versions/run-NNNN/ | e2e_fixture |  |
| AC8 | 7.8 异常安全 | 残留 .szr_new 不破坏正式 zip; 重启可清理/恢复 | e2e_fixture |  |
| AC9 | 7.9 中文文件名 | 中文文件名 UTF-8 编码写入 zip, python zipfile 可读 | 真实数据(含中文) |  |
| AC10 | 7.10 批量任务/退出码 | --batch 静默执行; --compare 返回 0/1/2 | CLI |  |
| AC11 | 7.11 UI 流程 | 比较→同步→确认→进度→摘要 可用 | Playwright |  |
| AC12 | 4.5 原子替换 | 旧 zip→.szr_old→替换→删备份 | 源码审查+e2e |  |
| AC13 | 4.5 锁 | 同步期间拒绝并发 | 源码审查 |  |
| AC14 | 真实数据 | D:\00synchronize\minus ↔ G:\minus.zip 全量同步 + 幂等 | 真实 |  |
