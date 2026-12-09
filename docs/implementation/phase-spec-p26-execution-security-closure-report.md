# P26 阶段报告：Mandatory Execution Security Closure

> **文档编号**：AF-PHASE-P26-REPORT@1
> **日期**：2026-11-09
> **范围**：P26 任务 §0–§16；强制执行安全闭包，关闭可绕过的成功路径
> **定位**：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> **基础阶段**：P25 Commit-time Authority Freshness
> **停止纪律**：零 commit/push/merge；RATIFIED=0；RELEASE_BLOCKED

---

## A. 环境与 Git

| 项 | 值 |
|---|---|
| Branch / HEAD | linux/linux-primary-migration / `af141eaa…cc327`（零提交） |
| 本地工具链 | rustc 1.96.1（offline，项目 CARGO_HOME） |
| fwq 工具链 | rustc 1.91.1（根盘已从 emergency_ro 恢复为 rw，可做原盘验收） |
| 资源约束 | `-j 1`、`RUST_TEST_THREADS=2`、无 guardian/cgroup、无外部 Provider/Storage/Signing |
| P25 基线 | 547/17/530，聚合 `d67fd19c…`；fwq 故障期分歧经 rsync checksum 补齐后一致 |

## B. 授权审计

仅允许内部 API 收紧与模型闭包；无 AFIDL/ABI、新 digest domain、数据库/持久后端、KMS/Signing/Anchor、正式 Registry/Golden 改动。新增能力全部 TEST_ONLY/内存模型。历史证据对账见
`phase-p25-final-evidence-reconciliation.md`：P24 补遗中“不同文件数相同 MD5”
标记为 `HISTORICAL_EVIDENCE_UNVERIFIABLE`，不回改原文。

## C. 源码事实审计（P26-ENTRY-SURFACE-INVENTORY）

四个 P0 旁路均由源码确认：freshness 是 `Option` 可省略；扁平 repair 独立
record_use→append；String commitment 生成器可产出 parser 拒绝的 key；guard 不读
grant/policy 对象。完整入口清单（visibility/所有者/处置）见
`p26-entry-surface-inventory.md`，无 UNVERIFIED 受保护写入口。

## D. P0-1 强制 Commit Freshness（INV-P26-01）

`AdmissionTransactionRequest.freshness` 由 `Option<&Expectation>` 改为必填
`&CommitAuthorityExpectation`，新增必填 `authority_snapshot`；`run` 在
clone-and-swap 前无条件调用 `CommitAuthorityGuard::check`，类型层面消除 None 成功
路径（ECV-001）。反例覆盖旧 revision/takeover/stale fence/stale CAS/ledger 变化/
token 替换/冲突 intent/UNKNOWN 重准入/双 writer，失败路径计数零增长。

## E. Commit Failure Safety

守卫与最终状态替换在同一 `&mut self` 受控序列；失败候选丢弃，不消耗
permit/proof、不推进 admission、不增加 start intent、不清除 UNKNOWN、不触碰
journal。同 transaction id 不同材料返回 ECV-006，幂等返回保留。

## F. P0-2 统一 Repair 事务路径（INV-P26-02）

新增 `RepairTransactionCoordinator::execute_borrowed`（`pub(crate)`）作为唯一
proof-consume + audit-append 写核心：prepare 零变更 → clone stream/ledger →
候选上 record_use/append → 全成功才写回。扁平 `execute_repair_authorized` 删除独立
写入逻辑并委托该核心（ECV-011）。R-A 下满足
`Repair Proof Consumed ⇔ Matching Repair Commit Fact`；R-B 部分提交由标记显式表达。

## G. Repair 崩溃/重投递

RP 场景由 prepare 前置检查、幂等查询、冲突拒绝、VOLATILE_STATE_LOST 覆盖；ACK
丢失只查询不重放（ECV-014），同 proof 跨操作 ECV-013，缺可信 stream/ledger
ECV-015。失败断言 stream 长度与 consumption 不变。

## H. P0-3 Canonical Commitment 强制（INV-P26-03）

新增 `bound_record_core_canonical`（强制 `ValidatedAppendIdentity`，raw `&str`
类型不匹配，probe E0308）；`issue_bound_test_witness` 增加
`parse_bound_v2_key` 门，非 canonical record 拒绝签发（ECV-019）。旧
`bound_record_core`/String 生成器保留为历史只读，legacy ECV-017、unknown ECV-018。

## I. P0-4 Grant/Policy 提交时权威（INV-P26-04）

必填 `GrantAuthorityBinding` + guard 的 `AuthoritySnapshot` 实时查找：快照不匹配
ECV-010、对象缺失 ECV-007、Revoked ECV-008、Expired/scope 收窄 ECV-009、revision
漂移 ECV-002。撤销是对真实 `object.state` 的运行时检查而非仅故障枚举；生产 Policy
Authority Store 缺失保持 `BLOCKED_MISSING_AUTHORITY_SOURCE`，不自造生产存储。

## J. ECV 诊断族与矩阵

新增 ECV-001..024（24 码，6 分组）；P26-F01..F24 故障（全部 ECV 诊断）与
P26-T01..T16 威胁，含 5 项不可防御残余风险。确定性注入，无 sleep/网络/Provider。
FTV/AEV/SAV 等历史族全部保留。

## K. 词汇兼容（关键决策）

AF 故障枚举保留 P25 `expected_diagnostic()`（FTV，第 17 门禁语料字节稳定），新增
`expected_ecv_diagnostic()`；guard 运行时返回 `ExecutionClosureError`。生产器
FTV-016 在 P26 runner 显式映射 ECV-016，模型错误类型不改动，历史 corpus 零改写。

## L. 第 18 门禁与独立 Oracle

`spec-check execution-security-closure`：model 0 错误、oracle **100/100**
（A12/B10/C12/D10/E10/F10/G10/H8/I8/J10）、8 投影字节钉死、4 类篡改负例。
18/18 spec-check 全部 EXIT=0。

## M. Release API Isolation

probe 扩至 **36 个编译负例**：新增 canonical raw-string（E0308）、
`execute_borrowed` 私有（E0624）、expectation grant 字段私有。环境性 E0432 不计入
隔离证据；allowed probe 保持构建。

## N. 恢复事实与跨平面

四事实平面（Audit/Admission/Invocation/Outcome）不合并；三类恢复中 production
durable 不可达；跨平面 P5/P8/P9 边界保持，journal/reducer/P3 零修改。

## O. 测试门

| 套件 | 数量（本地 1.96.1） |
|---|---|
| 全工作区通过 | **1712 passed / 0 failed / 0 ignored**（P25：1685，+27） |
| 结果行 | 204（P25：200，+4 新二进制） |
| 新增测试二进制 | execution_closure(6)、repair_path_closure(4)、commitment_enforcement(3)、af-spec execution_security_closure(9) |
| doctest compile_fail | 8/8 |
| 18 spec-check | 全 EXIT=0 |
| release probe | 36 编译负例 PASS |
| fmt/clippy | 0 error 0 warning；FMT_OK |

## P. Readiness

治理四计数全 0；允许 6 项模型级声明，禁止 6 项生产声明；durable 原型仍 PARTIAL；
release_readiness=RELEASE_BLOCKED；P17 applied=false。

## Q. 风险与阻断

Production Durable Backend、跨进程 Authority Store、Durable Consumption Ledger、
RunAdmissionRecord、Provider Idempotency、External Exactly-once、Trusted
Head/Anchor、Audit AFIDL、持久合同、Wire Schema、P17 未决项、CC17-05、C-4、
NAMING-1、P3 blockers、TODO-*、guardian/cgroup 全部保持。进程内任意代码执行与
跨进程篡改为显式模型边界外风险（T16）。

## R. 下一阶段审批输入

1. 强制 freshness 是否在单进程闭包（已达，跨进程未达）；
2. repair 是否唯一成功写路径（R-A 已统一，R-B 仅检测）；
3. canonical commitment 是否端到端闭包（witness 门已强制）；
4. grant/policy 撤销是否有运行时来源（TEST_ONLY 快照已验证，生产来源阻断）；
5. 真实 durable 能力仍需独立授权，本阶段不实施。

---

**P26 完成后停止。未经独立授权不得进入 P27、实施 Durable Backend 或修改冻结规范。**

---

## 附录 U：两机最终证据（fwq 原盘恢复后正式验收，2026-11-09）

### U.1 fwq 磁盘状态

P25 期间的 ext4 `emergency_ro` 已恢复：`mount` 显示 `/dev/sda2 ... (rw,relatime)`，
普通写入成功，tmpfs 已清空且无遗留 cargo 进程。P26 全部验收在恢复后的**正常原盘**
进行，不再是 P25 的 `TMPFS_VALIDATION_ONLY` 限定证据。P25 故障期两机分歧已通过
rsync `--checksum` 补齐，启动基线两机均为 `d67fd19c…`。

### U.2 两机证据对照

| 项目 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | `af141eaa…cc327` 零提交 | 相同 |
| 清单 path / M / ?? | 578 / 17 / 560 | 578 / 17 / 560 |
| `workspace-manifest-md5.py` 聚合 | `59f58065892d5e732addab082055f46a` | 相同 |
| rsync checksum 同步差异 | 零差异 | 零差异 |
| `cargo fmt --check` | FMT_OK | FMT_OK |
| clippy `--workspace --all-targets` | 0 error 0 warning | exit 0 |
| 全量测试 | 1712 passed / 0 failed / 0 ignored，204 结果行 | 同；逐二进制计数 `diff` 为空 |
| doctest compile_fail | 8/8 | 8/8 |
| spec-check 门禁 | 18/18 EXIT=0 | 18/18 EXIT=0 |
| release probe | 36 编译负例 PASS | 36 编译负例 PASS（E0308/E0624 等显式错误） |
| P26 corpus 独立再生成 md5 | `89d8ed868593f34e2b97325c2e9f3113` | fwq `python3 -I` 再生成相同 |
| P23/P24/P25 corpus md5 | `a83a56ce…`/`ca8537c4…`/`9a3382e8…` | 全部保持 |

### U.3 停止纪律终检

RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；22/11/13/5 词汇、
14 digest domain、ABI 775、P17 `applied=false` 保持；P18–P25 投影/门禁/矩阵/语料零改写；
全程零 commit/push/merge；发布状态 RELEASE_BLOCKED。
