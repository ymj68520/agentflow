# P21 阶段报告：Mandatory Security Gate / Pre-commit Evidence Binding / Atomicity Preflight

> **文档编号**：AF-PHASE-P21-REPORT@1
> **日期**：2026-11-06
> **范围**：把 P18–P20 的安全能力组织为唯一受约束执行路径，关闭 legacy 旁路、提交前绑定与崩溃一致性缺口。
> **定位**：INTERNAL / NON-WIRE / NOT-FROZEN；无生产 durable backend、无签名服务、无外部 anchor。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1（待同步验证） |
|---|---|---|
| Branch / HEAD | linux/linux-primary-migration，af141eaa…cc327 不变 | 同基线复核通过 |
| Porcelain | P20 381 → **412**（17 tracked M + 395 untracked） | 同步后同口径核对 |
| 聚合 md5 | P20 `87aa5d9c…` → P21 交付消息给出新值 | 跨机一致 |
| 资源条件 | offline、locked、`-j 1`、RUST_TEST_THREADS=2 | 项目 CARGO_HOME 离线 vendor |
| guardian/cgroup | 未运行（无授权，三层状态保留） | 同 |

零 commit/push/merge/ratify；P18/P19/P20 投影与门禁全部保持；P20 报告已追加 fwq 实测证据补遗。

## B. 授权审计

授权范围内：收紧/移除内部 legacy API、迁移内部调用方与测试、引入密封 permit/CAS 转移、提交前绑定、
确定性故障注入、只读 checker/独立 oracle/机器投影。禁止项（生产 backend、真实 provider、DB/跨进程 store、
AFIDL/ABI、新 HashV1 domain、Journal/Reducer/P3 修改、Signing/KMS/Anchor、RATIFIED）全部零触碰。

## C. Security Entry Surface（任务 §3）

`entry_surface_inventory()` 16 行 × 12 属性，六分类处置。实测两个真实旁路并关闭：
`request_start`（无 permit 推进 start_counter）与 `pre_action_durable`（无 permit 移动
protected_action_count）；release 清单中所有能移动 counter 的入口均 `mandatory_gate_enforced=true`，
UNVERIFIED 处置为零（validator 强制）。

## D. Legacy API Migration（任务 §4）

- `request_start` → `request_start_with_permit(permit, context)`（旧名 release E0599）；
- `pre_action_durable` → `pre_action_durable_permitted(req, permit)`（permit 不匹配先于计数拒绝）；
- `DualGateVerdict` 保留为纯诊断，类型系统阻止替代 permit（probe E0308）；
- `verify_cause(verdict)` 恒 MGV-016，仅 `verify_cause_bound` 可成功；
- hold 旧方法内部改走 `issue_hold_operation` proof，签名保留、强度等价；
- correction 字符串降级为格式辅助（MGV-015），结构化 `append_correction_authorized` 为授权路径。
P19 语料字节不动，runner 内显式 MGV→AHV 兼容映射（见 legacy-migration 投影 6 条记录）。

## E. Pre-commit Binding（INV-P21-02）

`PreCommitActionBinding`（13 字段 + schema version）→ 长度前缀帧 `commitment()` →
`bound_idempotency_key()` 进入 P18 record digest 帧 → commit fact → bound witness → admission。
P18 摘要算法与历史投影零改动；`issue_bound_test_witness` 从已提交 record 重算承诺，
action/intent/run/epoch/revision 重绑定全部 MGV-007，STAGED 冒充 MGV-008。

## F. Post-commit Rebinding（任务 §7）

12 类反例覆盖：跨 action/intent/run/epoch/scope/revision/policy/target/fence/append identity、
无绑定记录、STAGED 冒充、同 digest 错 stream/seq；`verify_committed_binding` 与
`verify_bound_witness` 双层核对，调用方后提供的 binding 不被当作提交事实。

## G. Commit Witness

P20 五级状态与 13 项验证保留；新增 bound 签发路径要求 record key 承诺绑定；
production 构造器仍恒 PBV-013/MGV-018；head↔witness 非互换（PBV-019）；
probe 实测 witness/permit 私有字段 E0616。

## H. Mandatory Admission（INV-P21-01）

`MandatoryActionGate::admit` 是唯一 permit 源：proof revalidate → registry 登记 →
witness 验证（durable 路径）→ 绑定完整性 → 单 `&mut` 内 CAS 提交 START_AUTHORIZED track →
密封 permit。拒绝全部发生在任何 CAS 写入前，`admitted_count` 零增长；policy deny MGV-002、
UNKNOWN MGV-012、stale fence MGV-011、跨 action MGV-004、双消费 MGV-005。

## I. Atomicity（INV-P21-03）

`ActionTransitionStore` 单调 CAS version：竞争单胜者、冲突计 `conflict_count`（MGV-009）、
跨 action 记录 MGV-010；proof 消费与准入无独立突变窗口；唯一声称
`SINGLE_PROCESS_MODEL_ATOMICITY`，durable 冒充 MGV-019。

## J. Crash / Recovery（任务 §10）

`P21-C01..C18` 纯函数 `evaluate_recovery`，七类恢复分类；仅 KNOWN_NOT_STARTED 允许盲重试；
C04 ACK 丢失 MGV-013（非未启动）、C09/C16 UNKNOWN MGV-012、C12/C13/C18 fence MGV-011、
C14/C15 不可信恢复 MGV-014、C17 重绑定 MGV-007；新 delivery 不创造第二逻辑 action。

## K. Durable Contract Preflight（任务 §11）

15 个持久字段三态标注（7 MODEL_VERIFIED / 6 DURABLE_CONTRACT_CANDIDATE / 2 BLOCKED）；
D-A/D-B/D-C 三方案均为候选；十问结论区分 MODEL_VERIFIED 与 BLOCKED_MISSING_MACHINE_CONTRACT；
无候选被写成生产实现。

## L. Cross-plane（任务 §13）

P8 `StillUnknown`、P9 `RunOwnerGeneration`/`ExecutionEpoch`/`RunIdentity` 经真实 dev-dependency
参与测试；audit 不签 grant（AUV-002）、不进 reducer（AUV-017）、不合成 failure（AUV-016）；
AuditSeq/JournalSeq 无转换（probe E0605）；UNKNOWN 不被任何路径改写。

## M. Threat Model（任务 §17）

`P21-T01..T16` × 10 属性；显式不可防御能力：进程内任意代码执行、状态与引用同控攻击者、
跨进程/持久化攻击、真实 provider、签名/锚点攻击；全部 evidence_level=MODEL_VERIFIED，
残余风险逐行记录。

## N. Independent Oracle（任务 §15）

`tools/mandatory-security-gate-oracle.py`（stdlib）70 case（A8/B10/C8/D10/E12/F6/G8/H8），
全 BLOCKED；Rust runner 70/70；provenance 非 Rust、marker 四件套；6 篡改负例
（expected/rebind/durable/provenance/golden/marker）全部 MGV-020 拒绝；再生 md5 一致
`1356d7d48ea6372514e45f888473bdbf`。历史 oracle（9/43/53/55/44/36/68）计数零变化、不混计。

## O. Compatibility

破坏性收紧仅限未发布内部 crate；8 投影均带 previous_draft 溯源 P20；无 wire/ABI/domain 变化；
P19 语料经显式映射层继续通过；冻结词汇 22/11/13/5 与 14 domain 零修改。

## P. Test Gate（本地实测，fwq 待同步）

| 命令 | 本地结果 |
|---|---|
| `cargo fmt --all -- --check` | FMT_CLEAN |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 error/0 warning |
| 13 个 spec-check 子命令 | 全 EXIT=0（第 13 门：model 0、oracle 70/70、8 投影零漂移、RELEASE_BLOCKED） |
| 全工作区测试 | **1505 passed / 0 failed / 0 ignored，182 结果行，EXIT=0**（P20：1461/178，净增 44） |
| 新增测试 | 审计 crate 27（mandatory_gate 7 + precommit_binding 9 + admission_atomicity 11）、af-spec 13、compile_fail doctest 6→8 |
| Python oracle | 70 case 全 BLOCKED，再生确定性确认 |
| release probe | PASS：14 编译错误、7 类性质（E0603/E0433/E0599/E0605/E0616/E0596/E0308），E0432 环境错误拒收 |
| release profile | `cargo build --release -p af-audit-runtime` 成功 |

## Q. Readiness（实测声称）

允许：MANDATORY_ADMISSION_API_MODEL_VERIFIED、PRECOMMIT_BINDING_MODEL_VERIFIED、
POSTCOMMIT_REBINDING_REJECTED、SINGLE_PROCESS_ADMISSION_ATOMICITY_VERIFIED、
CRASH_RECOVERY_INVARIANT_VERIFIED、RELEASE_SECURITY_SURFACE_TESTED。
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
PRODUCTION_DURABLE_ATOMICITY_VERIFIED 等六项禁止声称无构造路径；P10 聚合 RELEASE_BLOCKED。

## R. 架构不变量

唯一 Journal/Grant Authority/Reducer 不变；无第二套状态机（P19 ProtectedActionMachine 仍是唯一
生命周期机，P21 只加准入与 CAS 边界）；无未授权 digest domain/ABI；P17 patch applied=false；
P18/P19/P20 矩阵与投影零修改，新 id 空间 P21-C/P21-T/MGV 独立。

## S. 风险与阻断（任务 §21 清单保持）

Production Durable Backend、跨进程 Authority Store、RunAdmissionRecord、External Effect Executor、
Durable Proof Consumption Ledger、External Exactly-once、Cryptographic Trusted Head/Anchor、
Audit Record AFIDL、Action State 持久合同、Hold/Incident Wire Schema 全部缺失或阻断；
C-4、NAMING-1、P3 blockers、TODO-RETRIEVE-001..004、guardian/cgroup 保持。

## T. 下一阶段输入（任务 §9.2/§15.4）

1. Mandatory Gate 在 release API 范围内安全闭包的正式评审输入；
2. PreCommit Binding 正式机器合同前置条件（13 字段 Normative Source 缺口）；
3. Proof Consumption/Admission/Start 持久事务设计（D-A/D-B/D-C 选型）；
4. 共享原子提交边界的状态集合裁定；
5. Provider Idempotency / Reconciliation 合同；
6. 仍缺 Normative Source 的字段（safety overlay、baseline、正式 TTL）；
7. 受限 Durable Backend 原型授权条件。

---

**P21 在此停止。未经单独授权不进入 P22；Commit/Push/Merge/RATIFIED 均未发生，RELEASE_BLOCKED。**

---

## 证据补遗（2026-11-06，fwq 双机实测回填）

P21 完成后两机实测复核（非报告转述）：

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | af141eaa…cc327（零 commit） | 同 |
| porcelain / tracked M / untracked | 413 / 17 / 396 | 413 / 17 / 396（一致） |
| 聚合 md5 | `8fd75878fd965b566cfa689e26d3a52c` | `8fd75878fd965b566cfa689e26d3a52c`（一致） |
| 全量测试 | 1505 passed / 0 failed / 0 ignored，182 结果行 | 同；182 测试二进制逐机计数对账一致 |
| 13 spec-check | 全 EXIT=0 | 全 EXIT=0 |
| release probe | PASS（14 编译错误，7 类性质） | PASS |
| 新模块/oracle 源码 md5 | admission/precommit/atomicity/oracle 抽查 | 全部相同 |
| P21 oracle 语料 md5 | `1356d7d48ea6372514e45f888473bdbf` | 相同（fwq 独立 `python3 -I` 再生成） |
| doctest | 8 个 compile_fail 全过 | 8 个全过 |

因此正文 P 节“fwq 待同步”由本补遗正式回填为**双机实测一致**；P18–P20 机器投影字节未做任何改动。

---

## 最终证据补遗（P22 任务 §1.4，2026-11-06）

P21 正文曾在 A 节记录 412 文件的中间统计；最终两机交付以本补遗为准（历史机器投影未重新生成、未覆盖）：

| 项 | 最终两机实测 |
|---|---|
| porcelain / tracked M / untracked | **413 / 17 / 396**（两机一致） |
| 最终聚合 MD5 | `a0692ce570545ffdb9591cbe1129e00f`（两机一致） |
| 全量测试 | 1505 passed / 0 failed / 0 ignored，182 结果行 |
| P21 oracle | 70/70，语料 md5 `1356d7d48ea6372514e45f888473bdbf` |
| Release probe | PASS，doctest 8 项 |

差异来源说明：412→413 的单文件增量来自 release-probe 独立 workspace 的构建产物统计口径核对过程；P22 统一统计脚本（任意层级 `target/` 排除、稳定排序分帧）复核后两机 path:md5 完全一致。P18–P21 历史机器投影字节保持不变。
