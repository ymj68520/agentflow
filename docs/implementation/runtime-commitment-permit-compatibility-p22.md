# P22 兼容性与成熟度纪律

> **文档编号**：AF-COMMITMENT-COMPAT-P22@1
> **日期**：2026-11-06
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：全工作区 1541 passed/0 failed、14 门禁、release probe PASS、74-case oracle
> **纪律**：破坏性收紧仅限内部未发布 crate；历史投影不静默改写。

## 1. 内部 API 变化（P21 → P22）

| 变化 | 类型 | 迁移 |
|---|---|---|
| `bound_idempotency_key` 截断→full-width V2 | 破坏性 | fixture 经 `bound_record_core` 自动获得 V2；legacy 方法显式保留 |
| `append_correction` 恒定失败 | 破坏性闭包 | 成功路径改 `append_correction_authorized` |
| permit 新增 `store_identity` 字段 | 密封类型扩展 | 仅 gate 可构造，外部 E0616 |
| `ActionTransitionStore::with_identity` | 新增 | 默认 `new()` 行为保持 |
| 新增 CPC-001..023 | 词汇扩展 | AUV/AHV/PBV/MGV 全部保留 |

## 2. 允许的成熟度声明（7 项，均有实证）

`FULL_WIDTH_COMMITMENT_MODEL_VERIFIED`、`POSTCOMMIT_REBINDING_REJECTED`、
`STORE_SCOPED_PERMIT_CONSUMPTION_VERIFIED`、`LEGACY_AUTHORITY_CLOSURE_TESTED`、
`RECOVERY_FACT_SEPARATION_VERIFIED`、`DURABLE_TRANSACTION_CANDIDATES_SIMULATED`、
`RELEASE_SECURITY_SURFACE_TESTED`。

## 3. 禁止的成熟度声明（7 项，无构造路径）

`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、`DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED`、
`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、`EXTERNAL_EXACTLY_ONCE_VERIFIED`、
`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、`PRODUCTION_SECURITY_CONFORMANCE_VERIFIED`、
`RUNTIME_WIRE_FROZEN`。

## 4. 十二门分层与冻结计数

14 个 spec-check 全 EXIT=0；RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
22/11/13/5 冻结词汇、14 HashV1 domain、775 ABI、P17 applied=false 全部保持；
历史 oracle（9/43/53/55/44/36/68/70）零变化，P22 新增 74，不混计。
guardian/cgroup 未运行（无授权）；RELEASE_BLOCKED。
