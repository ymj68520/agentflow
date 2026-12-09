# P24 事务成熟度与发布纪律（spec §24.1/§24.2）

> **文档编号**：AF-TRANSACTION-APPROVAL-P24@1
> **日期**：2026-11-07
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：第 16 门禁、release probe（30 负例）、76-case oracle
> **纪律**：只允许模型级声明；`RELEASE_BLOCKED` 保持，RATIFIED 为 0。

## 1. 允许的成熟度声明（8 项）

1. `STORE_AUTHORITY_ENFORCEMENT_MODEL_VERIFIED`
2. `LEDGER_OWNER_INTEGRATION_VERIFIED`
3. `REPAIR_ISSUER_PROVENANCE_MODEL_VERIFIED`
4. `COMMITMENT_COMPATIBILITY_VERIFIED`
5. `ORACLE_INDEPENDENCE_REVIEWED`
6. `DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED`
7. `DA_CRASH_RECOVERY_INVARIANTS_VERIFIED`
8. `RELEASE_SECURITY_SURFACE_TESTED`

每项都有模型代码、确定性测试与独立 oracle 期望三方支撑。

## 2. 禁止的成熟度声明（8 项）

`PRODUCTION_STORE_AUTHORITY_VERIFIED`、
`PRODUCTION_DURABLE_LEDGER_VERIFIED`、
`DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED`、
`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、
`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED`、
`DURABLE_BACKEND_APPROVED`、
`RUNTIME_WIRE_FROZEN`。对应守卫诊断为 AEV-007/AEV-022/AEV-023/AEV-024 与
`PRODUCTION_STORE_AUTHORITY_BLOCKED` 常量。

## 3. 治理计数（恒零）

`ratified_decisions = 0`、`field_closed = 0`、`machine_registered = 0`、
`conformance_frozen = 0`；P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied = false`；
证据库存仍恰好 1 个 missing source、0 个 durable 主张。

## 4. Release 安全面

- denied probe 在 1.96.1 下产生 E0423/E0433/E0451/E0596/E0599/E0603/E0605/
  E0616/E0624/E0308 等显式可见性/类型错误，环境性错误（can't find crate
  等）被 verify.sh 显式拒绝；
- 新增 P24 负例覆盖伪造 token/context/view、私有绑定方法、私有事务工作集
  与私有 `StoreGeneration` 构造；
- allowed probe 继续构建，文档化公开 API 未被破坏。

## 5. 发布结论

模型事务的所有证据都停留在 `MODEL_VERIFIED`/`BLOCKED` 级别；durable backend、
跨进程权威、外部 exactly-once 与生产线性化没有机器合同。发布就绪状态保持
`RELEASE_BLOCKED`，任何 P25+ 升级都需要独立授权与新的机器合同，不能由
P24 模型测试推断。
