# P32 Legacy State Ownership Migration — A–T 阶段报告

> 文档：`phase-spec-p32-legacy-state-ownership-closure-report.md`
> 状态：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 分支：`linux/linux-primary-migration`　HEAD：`af141eaa3b3c45cb7aad2b683792efc5c79cc327`
> 阶段裁定：**P32_MODEL_CLOSED**（所有权与失败关闭在内存模型内闭合；生产级崩溃/分布式/持久仍 BLOCKED）
> 发布状态：**RELEASE_BLOCKED**

## A. Environment / Git

单 Linux 主机、内存确定性模型；无 fwq/ssh/双机/真实后端。rustc/cargo 1.96.1、Python 3.12.3（oracle 以 `python3 -I`）。
`Cargo.lock` MD5 `bb48df48…` 与 P29–P31 一致，无新外部依赖。porcelain 条目 311（折叠口径），逐文件 Manifest 展开 828 路径，聚合 MD5 `31d36691…`。

## B. Authorization Audit

变更落在授权范围：收紧未冻结内部 Rust API、聚合迁移、诊断/测试/第 24 门禁/投影/文档。未改 Canonical
Journal/Reducer/P3 身份算法/正式 Registry/Portable Golden，未分配 AFIDL/ABI、未注册 HashV1 domain、未 commit/push。

## C. Legacy API Inventory

三入口逐符号审计见 `p32-legacy-protected-api-compatibility-inventory.md`，含 current_signature、
success_behavior、frozen_reference、normative_status、state_owner、migration、回归影响与 blocker。

## D. Frozen Contract Analysis

四级约束分离：FROZEN_MACHINE_ARTIFACT（磁盘 JSON，不执行 Rust）、HISTORICAL_TEST_EXPECTATION（可迁移调用点）、
UNFROZEN_RUST_API（双 `&mut` 入口，已收紧）、NORMATIVE_PUBLIC_CONTRACT（未发现要求双所有者成功的来源）。
无 FROZEN_CONTRACT_CONFLICT，历史 JSON 字节零改动，计数机器固定为 0。

## E. Aggregate Ownership Migration

`ProtectedAppendState` 成为唯一受保护成功边界；recorder 删除自有 ledger 改收 `&mut ProtectedAppendState`，
correction 同理；所有测试/af-spec 夹具在 test-only 脚手架内聚合提交后物化回测试 stream，不重新打开 release 双所有者入口。

## F. Protected Append Single Publication

`run_protected_append` 一次克隆、一次 `*state=...` 交换；七阶段提交前故障零变更（LM-05..08、uw01）。
`single-publication.draft.json` 固定 `legacy_dual_owner_success_entries=0` 与
`single_publication_fully_closed_across_all_entries=true`。

## G. Correction/Pre-action Integration

两条链保留 P28/P29 完整操作绑定（stream/seq/evidence/operation/revision/append-identity）与 PCV 诊断顺序，
仅替换所有权载体；recorder 的审计提交与其 witness/action-count 维持不同事实平面，不互相推断。

## H. Repair Compatibility

`RepairTransactionLedger` 维持既有单克隆-单交换，未被拆成外部 stream/proof 两次写入（LM-15）。

## I. Protected Fact Classification

新增 `CommitFactProtectionClass { Protected, General, Unknown }`，作为
`CommitAuthorityWorkingSet.protection_class` 与事实在同一候选提交，由不可变 record category 权威派生。
`classify_fact` 对缺失 generation 返回 Unknown；fc01/fc07/fc_unknown 覆盖健康、类丢失失败关闭、未知 generation。

## J. Witness Authority

四入口（test/protected/bound/production）统一走权威分类：PROTECTED 需 domain 且三信号一致、GENERAL 不得携带
受保护元数据、UNKNOWN 拒绝（PBV-022）；production 恒 PBV-013。三索引同时丢失但 class 在场仍正确分类，
class 也丢失则失败关闭，绝不默认 general（FC-07/12/16）。

## K. Panic/Unwind

四类故障区分：Result::Err（七阶段）、panic unwind（catch_unwind 证明交换前零变更且所有者可复用，uw02）、
process abort（UNVERIFIED）、durable crash（BLOCKED）。源码审计受保护模块零 impl Drop、零内部可变性、零 unsafe、
默认 unwind。仅声明 PRE_PUBLICATION_UNWIND_MODEL_VERIFIED。

## L. Recovery/Idempotency

八态语义与禁止推断链保留；ACK 丢失仅查询（LM-11），不同材料重投冲突（LM-12），无第二状态机。

## M. Storage Contract

`TransactionStateStore` 两类内存实现、四类 durability claim 全拒；CAS/fence 合同不回归。

## N. Durable Admission

评审保持 PROTOTYPE_CONTRACT_PARTIAL，不升级 READY_FOR_REVIEW；审批输入仅备下一阶段独立授权，无后端、无 fsync/rename/kill。

## O. Release API

编译负例 96 → 108（#97–108 覆盖私有 working set、protection class、内部驱动/inserter、聚合私有字段、
class-loss 钩子等），verify.sh rc=0；运行时 harness `legacy_migration.rs`（LM-01..16）+ `unwind_boundary.rs`。

## P. Independent Oracle

`tools/legacy-state-ownership-oracle.py`，stdlib、`python3 -I`、不读 Rust；A16/B18/C18/D16/E16/F14/G14/H14/I14/J12
共 152 案例，24 RUNTIME + 128 STRUCTURAL 逐案标注，10 类篡改负例，全 BLOCKED，MD5 `adeac1e0…`。
Rust runner 152/152 通过；期望与实际不一致时按 §12.3 先保存再对齐真实发射码（如 head-CAS 实际 PCV-020、witness 实际 PBV-022）。

## Q. Test Gate

第 24 门禁 `legacy-state-ownership-closure`：模型校验（含运行时 LSV-001 拒绝、三态分类、unwind 边界、
冻结面）→ 152 oracle → 8 投影字节比对，EXIT=0。af-spec 集成测试 11 个，含 5 类 provenance/count/marker/expected 篡改。

## R. Compatibility/Readiness

LSV-001..040 纯新增；历史诊断族零重编号；P18–P31 语料字节零改写（P31 corpus MD5 保持 `0f1c3eb3…`）；
24/24 门禁 EXIT=0；治理四计数 0。

## S. Residual Risks

process abort 原子性、真实 crash durability、文件系统恢复、跨进程/分布式权威线性化、外部 exactly-once、
真实持久后端全部 BLOCKED/UNVERIFIED；内存模型结论不外推到这些维度。

## T. Next-phase Inputs

已具备提出“真实本地 Durable Prototype”独立授权申请的材料（20 字段/15 合同/12 约束/14 准入项 + 单一所有权已闭合），
但本阶段不实施、不进入 P33。

## 量化证据（终检）

| 指标 | P31 | P32 |
|---|---:|---:|
| spec-check 门禁 | 23 | 24（全 EXIT=0） |
| 独立 oracle 案例 | 144 | 152（24 RUNTIME + 128 STRUCTURAL） |
| release 编译负例 | 96 | 108 |
| af-audit-runtime 测试 | 549 | 566 |
| af-spec 测试 | 514 | 525 |
| 全工作区（lib+集成 / doctest） | 1943 / 11 | 1971 / 11 |
| 全工作区总计 | 1954 | 1982（0 失败 / 0 忽略） |
| 新增诊断 | LIV/PBV-022 | LSV-001..040（+ PCV 跨族 LSV-001） |
| 故障/威胁矩阵 | 32/20（LIV） | 40/24（LSV） |
| fmt / workspace clippy | exit 0 | exit 0（-D warnings） |
| release build | exit 0 | exit 0 |
