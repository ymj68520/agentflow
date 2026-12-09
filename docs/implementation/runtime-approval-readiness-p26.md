# P26 批准与成熟度纪律

> **文档编号**：AF-APPROVAL-READINESS-P26@1
> **日期**：2026-11-09
> **机器投影**：`approval-readiness.draft.json`
> **纪律**：Readiness 保持 RELEASE_BLOCKED，治理四计数为 0。

## 1. 允许的成熟度声明（6 项，模型级）

- `COMMIT_FRESHNESS_MANDATORY_MODEL_VERIFIED`
- `REPAIR_SINGLE_TRANSACTION_PATH_VERIFIED`
- `COMMITMENT_PRODUCER_PARSER_CLOSED`
- `GRANT_POLICY_COMMIT_AUTHORITY_MODEL_VERIFIED`
- `EXECUTION_RECOVERY_INVARIANTS_VERIFIED`
- `RELEASE_SECURITY_SURFACE_TESTED`

## 2. 禁止的成熟度声明（6 项）

`PRODUCTION_STORE_AUTHORITY_VERIFIED`、
`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、
`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、`DURABLE_BACKEND_APPROVED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED`、`RUNTIME_WIRE_FROZEN`。生产裁定在类型系统中
不可达，durable overclaim 由 ECV-023 拒绝。

## 3. 冻结与治理

22 journal events、11 commands、13 opcodes、5 decisions、14 HashV1 domains、
ABI 775、SpecificationId/Rule Registry、Journal/Reducer/P3、Analysis8、portable
golden、P17 `applied=false` 全部保持；P18–P25 oracle 与投影零改写。
RATIFIED / FIELD_CLOSED / MACHINE_REGISTERED / CONFORMANCE_FROZEN 恒为 0。

## 4. 词汇演进纪律

ECV-001..024 是新增族，不复用 AEV/FTV/SAV 表达新语义。历史族全部保留：
P25 AF 故障的 `expected_diagnostic()` 仍返回 FTV（第 17 门禁语料字节稳定），
P26 通过 `expected_ecv_diagnostic()` 与 guard 的 `ExecutionClosureError` 表达闭包
语义；生产器 FTV-016 在 P26 runner 显式映射为 ECV-016，模型错误类型不被改动。

## 5. 阻断清单

Production Durable Backend、跨进程 Authority Store、Durable Consumption Ledger、
RunAdmissionRecord、Provider Idempotency、External Exactly-once、Cryptographic
Trusted Head/Anchor、Audit AFIDL、Action/Store 持久合同、Hold/Incident Wire
Schema、P17 PATCH_PARTIAL/WIRE_LOCATION_UNDECIDED、CC17-05、C-4、NAMING-1、
P3 blockers、TODO-RETRIEVE-001..004、TODO-ARTIFACT-006、guardian/cgroup 全部保持。
