# sync_zip_rust 团队章程 (Team Charter)

日期: 2026-12-18
目标: 以软件工程方法完成 sync_zip_rust，并用真实数据 D:\00synchronize\minus ↔ G:\minus.zip 验收。

## 角色与职责 (RACI)
| 角色 | 负责人 | 职责 | 交付物 |
|---|---|---|---|
| TL 项目经理 | Team Lead | 范围/优先级/验收决策，集成 | docs/TEAM.md, 最终验收结论 |
| BA 需求分析 | 需求 analyst | 把 PRD §7 验收标准转成可测用例矩阵 | docs/acceptance_matrix.md |
| ARCH 架构/评审 | 架构 reviewer | 对照 PRD 审计 src/*，找缺陷(P0-P3) | docs/code_audit.md |
| DEV 实现 | 开发工程师 | 修复审计缺陷 | src/*.rs 变更 + 构建通过 |
| QA 测试 | 测试工程师 | 夹具自动化测试 + 真实数据端到端 | tests/e2e_test.py, docs/TEST_REPORT.md |
| SRE 发布 | 运维 | release 构建、服务重启、提交推送、清理 | git commit, 运行中的服务 |

## 工作分解 (WBS)
W1 [BA] 验收矩阵（PRD §7 共11条 → 测试用例）
W2 [QA] 真实数据首同步: D:\00synchronize\minus -> G:\minus.zip, 校验 zip 完整性/条目/CRC/时间
W3 [ARCH] 代码审计（compare/sync/state/index/server/main）
W4 [DEV] 修复高优先级缺陷并重编译
W5 [QA] 夹具自动化测试套件（双向/镜像/更新/冲突/内容比较/过滤/版本/崩溃恢复/退出码）
W6 [QA] 真实数据回归：幂等(二次 compare 全 Equal)、增删改传播(带清理)
W7 [SRE] commit/push、服务重启、清理临时文件
W8 [TL] 验收：核对验收矩阵、输出最终报告

## 里程碑门禁
- 门禁1: 首同步后 zip 可打开、条目数=本地非排除文件数、CRC 全一致
- 门禁2: 二次 compare: only_left=only_right=conflict=0, equal=total
- 门禁3: `cargo test` 全过 + 夹具 E2E 全过
- 门禁4: git clean (仅预期改动) + 推送成功
