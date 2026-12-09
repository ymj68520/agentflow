# P23 兼容性与成熟度纪律

> **文档编号**：AF-STORE-AUTH-COMPAT-P23@1
> **日期**：2026-11-07
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：全工作区 1582 passed/0 failed、15 门禁、release probe、74-case oracle
> **纪律**：破坏性收紧仅限内部未发布 crate；历史投影不静默改写。

## 1. 内部 API 变化（P22 → P23）

| 变化 | 类型 | 迁移 |
|---|---|---|
| `execute_repair(verdict)` 恒定 SAV-010 | 破坏性闭包 | `RepairAuthorityIssuer` + `execute_repair_authorized` |
| 新增 SAV-001..024 | 词汇扩展 | AUV/AHV/PBV/MGV/CPC 全部保留 |
| Store identity 四级信任 | 新增模型 | label 构造仍公开但不产生权威 |
| `parse_bound_v2_key` 严格解析 | 新增 | 既有 V2 key 全部符合规范 |
| 条件 D-A 选型 | 新增结论 | 非生产批准 |

## 2. 允许的成熟度声明（8 项）

`STORE_AUTHORITY_PROVENANCE_MODEL_VERIFIED`、`LEDGER_OWNERSHIP_MODEL_VERIFIED`、
`STORE_LIFECYCLE_INVARIANTS_VERIFIED`、`REPAIR_OPERATION_AUTHORIZATION_MODEL_VERIFIED`、
`LEGAL_HOLD_TRUST_BOUNDARY_TESTED`、`COMMITMENT_CANONICALIZATION_MODEL_VERIFIED`、
`DURABLE_CANDIDATES_COMPARATIVELY_ASSESSED`、`RELEASE_SECURITY_SURFACE_TESTED`。

## 3. 禁止的成熟度声明（9 项）

`PRODUCTION_STORE_AUTHORITY_VERIFIED`、`PRODUCTION_DURABLE_LEDGER_VERIFIED`、
`DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED`、`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、
`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、`EXTERNAL_EXACTLY_ONCE_VERIFIED`、
`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、`PRODUCTION_SECURITY_CONFORMANCE_VERIFIED`、
`RUNTIME_WIRE_FROZEN`。

## 4. 冻结与门禁

15 个 spec-check 全 EXIT=0；RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
22/11/13/5 冻结词汇、14 HashV1 domain、775 ABI、P17 applied=false 保持；
历史 oracle（9/12/21/36/43/44/53/55/68/70/74）零变化，P23 新增 74 不混计；
guardian/cgroup 未运行；RELEASE_BLOCKED。
