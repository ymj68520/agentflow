# P31 Release-reachable Transaction Authority Closure — A–T 阶段报告

> 文档：`phase-spec-p31-release-transaction-authority-closure-report.md`
> 状态：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 分支：`linux/linux-primary-migration`　HEAD：`af141eaa3b3c45cb7aad2b683792efc5c79cc327`
> 阶段裁定：**P31_PARTIAL_BLOCKED**（理由见 T 节）　最终发布状态：**RELEASE_BLOCKED**

## A. Environment / Git

单 Linux 主机、本地内存确定性模型；无 fwq、无 ssh、无双机对账、无真实持久后端。
工具链 rustc/cargo 1.96.1、Python 3.12.3（oracle 以 `python3 -I` 运行）。
`Cargo.lock` 内容 MD5 `bb48df4897a17ca3d2281e303f6250f0`，与 P29/P30 一致，未新增
外部依赖。HEAD 为完整 40 字符 SHA（纠正 P29 证据中的异常短字符串，见 P30 补遗）。

## B. Authorization Audit

六条不变量 INV-P31-01..06 逐条核验；所有变更落在授权范围（内部 Rust 闭包、诊断、
测试、af-spec 门禁、投影、文档），未触碰 Canonical Journal、Reducer、冻结 Registry、
生产身份算法，未做 git commit/push/merge。

## C. Release Reachability

17 个受保护相关入口逐一处置（`p31-release-transaction-entry-inventory.md`）。
`unexplained_protected_success_entries=0`，并由第 23 门禁的
`release-entry-surfaces` 投影机器固定。外部 crate 不可达的私有面由 96 个拒绝编译
探针证明（新增 85–96）。

## D. State Ownership

主边界 `ProtectedAppendState{stream,ledger}` 是单一受控所有者，内含 stream、
permit 单次使用索引、append 幂等索引与 stream 幂等映射；一次克隆、一次聚合交换。
旧双 `&mut` 所有者只在兼容薄层内被临时聚合替代，调用方两个所有者的回拆发生在聚合
提交之后。`RepairTransactionLedger` 与 D-A backend 维持各自既有单聚合交换，未产生
第二状态机。

## E. Legacy Entry Closure（限制核心）

`consume_and_append`、`pre_action_durable_permitted`、`append_correction_authorized`
仍能成功创建受保护事实（冻结合同要求保留），但全部收敛到同一
`run_protected_append` 校验算法，不存在第二套授权规则。其发布到两个外部所有者是
RESTRICTED_SUCCESS_PARTIAL：仅证明 `Result::Err` 原子性，panic/unwind 显式
UNVERIFIED（全 crate 无 Drop/catch_unwind/panic hook）。该限制被
`single-publication.draft.json` 与 af-spec 测试机器固定，无法被静默升级为完整闭合。

## F. Single Publication

聚合路径的形式化发布点唯一：`*state = ProtectedAppendState { .. }`。七个提交前
故障阶段严格零变更（sp02_to_sp05 实测），ReturnAck 仅在提交后扣留 ACK。兼容薄层
不计为单聚合发布；跨两回拆移动的 panic 窗口不声称可证。

## G. Fault / Panic Boundary

故障仅为显式枚举注入，无 sleep/时序/真实终止。`TransactionFaultStage` 十阶段，
仅 ReturnAck 可留提交。panic/unwind 原子性诚实标 UNVERIFIED；真实 Durable
recovery 为 UNVERIFIED。

## H. Storage Contract

`TransactionStateStore` 维持两类内存实现、十二能力；fsync/durable ACK/restart/
linearization 四类持久声称全拒；无第二 journal/opcode/reducer；20 个持久字段候选、
15 个事务合同、12 项资源约束维持评审。

## I. Durable Prototype Admission

`evaluate_prototype_admission()` 恒 PROTOTYPE_CONTRACT_PARTIAL；不升级为
READY_FOR_REVIEW；`reject_durable_overclaim(true)` 报 FTV-020。未实施任何
SQLite/RocksDB/文件适配器，未做 fsync/rename/kill/restart 实验。审批输入仅备下一
阶段独立授权。

## J. Witness Authority（全入口覆盖）

四个 witness 入口（`issue_test_witness`、`issue_protected_test_witness`、
`issue_bound_test_witness`、`production_durable_witness`）全部受统一守卫。
`is_protected_fact` 三信号失败关闭；domain 缺失分别 PBV-022 / TIV-013；普通历史
witness 不回归；TEST_ONLY 生产提升恒 PBV-013。cf11（domain 移除）、cf12（index+
domain 同时移除，由 transaction_index 兜底）证明无失效打开。

## K. Commit Fact Integrity

`CommitAuthorityWorkingSet` 六字段一次交换；fact/domain/protected_index/
transaction_index 跨平面 `validate_candidate` 与 `verify_aggregate_integrity`
双向校验；悬空索引 TIV-012、fact 无 domain TIV-009、无索引 TIV-010 词汇保留。

## L. Current-at-Commit Freshness（协调证明）

候选前首次 `resolve_current_revision`+`revalidate`，交换前第二次解析并以
`CurrentAuthorityRevision: PartialEq` 比较整份密封裁决（含 source 身份/revision/
marker），不一致 TIV-017。源码证据：三个权威文件无任何内部可变性
（Cell/RefCell/UnsafeCell/Atomic/Mutex/unsafe 均无）；提交期 registry 为 `&`
借用、仅 `&mut self` 可改 working、registry 仅 `&mut publish` 推进，故单进程内
两次解析之间不存在未受控写者。结论限定单进程单所有者；跨对象/跨进程原子线性化
仍 BLOCKED（LIV-021 词汇）。

## M. Transaction Identity / Idempotency

三索引分工（见主题 6）；相同身份同材料幂等不产生第二条记录，同身份异材料
TIV-006/PCV-024，跨事务 PCV-021，permit 跨身份 TIV-007。

## N. Recovery Lineage

恢复八态保持；`ProtectedAppendState::recover` 与 `commit_recovery_view` 对缺失
平面给 UNKNOWN/RECOVERY_REQUIRED/VOLATILE_STATE_LOST，绝不重建空状态；禁止
`追加⇒消费⇒事实⇒witness⇒准入`、`缺 ACK⇒NOT_APPLIED` 推断链。

## O. Fault Matrix / Threat Matrix

`p31_matrix.rs`：32 故障行（15 字段，含 release_entry/state_owner/commit_boundary/
mutation_stage/forbidden_transition/expected_diagnostic/resulting_fact_set/
recovery_verdict/test+oracle 引用）+ 20 威胁行（7 字段），全部 MODEL_VERIFIED，
ID 连续唯一，含 4 个自检。

## P. Independent Oracle

`tools/release-transaction-authority-oracle.py`，stdlib、`python3 -I`、不读 Rust
输出；A14/B14/C16/D16/E16/F14/G14/H12/I14/J14 共 144 案例，12 类篡改负例，全部
freeze BLOCKED，无 GOLDEN_FROZEN，MD5 `0f1c3eb3c2a9926f83117c4348271586`。
Rust runner 144/144 通过，其中 16 RUNTIME 实测、128 STRUCTURAL 真实类型/常量断言，
逐案标注验证类型。

## Q. Test Gate（第 23 spec-check）

新增 `runtime_release_transaction_authority/{mod,oracle,projection}.rs` 与
`spec-check release-transaction-authority-closure`。校验器做真实模型规则（词汇/
矩阵/故障阶段/存储类/持久声称/原型评审/冻结面/P17 patch/旧边界 PARTIAL 钉死），
非 JSON 字段或码范围检查；三阶段：模型校验 0 错误 → 144 oracle → 8 投影字节比对，
EXIT=0。af-spec 集成测试 11 个，含 5 类 provenance/count/marker/expected 篡改拒绝
与 PARTIAL 披露测试。

## R. Release Probe / Runtime Harness

拒绝编译探针 84 → 96（#85–96 覆盖聚合私有字段、内部驱动、witness 构造、密封
revision、admission permit、生产 witness 等），`verify.sh` rc=0，required-code
性质（E0451/E0603/E0599/E0605/E0616/E0596/E0308/E0624）齐备。运行时 harness
`release_p31_surface.rs` 9 测试 + 复用 P29/P30 surface。

## S. Compatibility / Frozen Surfaces

纯新增 LIV-001..036 与 PBV-022；全部历史诊断族零重编号；协调器公开签名不变，
P30 oracle 零改动。冻结面 22/11/13/5、14 HashV1 域、ABI 775、Spec 74、Rules 531
不变；P18–P30 语料零改写（全量清点见 historical-evidence-inventory）；治理四计数
0；23/23 门禁 EXIT=0。

## T. Residual Production Blockers / Verdict

未闭合：① 三个 Release 可达旧成功入口的全路径单一发布在 panic/unwind 维度
UNVERIFIED（受限成功，非完整聚合发布）；② 权威新鲜度仅单进程模型结论，跨进程/
分布式线性化 BLOCKED；③ 无真实持久后端，durable recovery/ACK/restart 全
UNVERIFIED；④ Provider 结果 UNKNOWN、外部 exactly-once UNVERIFIED。
生产阻断项 PRODUCTION_DURABLE_BACKEND / PRODUCTION_AUTHORITY_ROOT /
PRODUCTION_AUTHORITY_LINEARIZATION / DISTRIBUTED_PERMIT_SINGLE_USE 全部保持
BLOCKED，RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0，
RELEASE_READINESS=RELEASE_BLOCKED。

**裁定 P31_PARTIAL_BLOCKED**：聚合主路径满足 INV-P31-01 模型级单一发布且 witness/
freshness/idempotency/recovery 闭包经机器验证，但因旧入口受限成功语义未达“全部
Release 可达受保护成功路径完整单一发布”，不使用 P31_COMPLETE_MODEL_VERIFIED。
不进入 P32。

## 量化证据（终检后回填）

| 指标 | P30 | P31 |
|---|---:|---:|
| spec-check 门禁 | 22 | 23（全 EXIT=0） |
| 独立 oracle 案例 | 136 | 144（16 RUNTIME + 128 STRUCTURAL） |
| release 拒绝编译探针 | 84 | 96（verify rc=0） |
| af-audit-runtime 测试 | 534 | 549 |
| af-spec 测试 | 503 | 514 |
| 全工作区测试（lib+集成） | 1928 | 1943 |
| Doctest | 12 | 11（实测，compile_fail 门禁不变） |
| 全工作区总计 | 1928 | 1954（0 失败 / 0 忽略） |
| LIV/PBV 新增诊断 | — | LIV-001..036 + PBV-022 |
| 故障/威胁矩阵 | 32/20（TIV） | 32/20（LIV） |
| fmt / workspace clippy | exit 0 | exit 0（-D warnings） |
| release build af-audit-runtime | exit 0 | exit 0 |
