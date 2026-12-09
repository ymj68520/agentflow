# P25 兼容性与成熟度纪律（spec §11/§12/§16）

> **文档编号**：AF-FRESHNESS-COMPAT-P25@1
> **日期**：2026-11-07
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：全工作区回归、17 门禁、release probe 34 负例
> **纪律**：破坏性收紧仅限内部未发布 crate；历史投影不静默改写。

## 1. 内部 API 变化（P24 → P25）

| 变化 | 类型 | 迁移 |
|---|---|---|
| 新增 FTV-001..026 | 词汇扩展 | AUV..AEV 全部保留 |
| registry 增加 authority_revision | 字段扩展 | 既有构造路径自动维护 |
| `CommitAuthorityExpectation/Guard` | 新增密封 API | 事务请求新增可选 freshness 字段 |
| `RepairTransactionCoordinator` | 新增事务路径 | 扁平 execute 保留，新代码走 coordinator |
| `ValidatedAppendIdentity/CanonicalBoundCommitmentKey` | 新增密封类型 | 旧 String 构造器保留供迁移 |
| outbox 错误码 | 保持 AEV-023 | 语料记录真实代码，不制造 FTV 重复 |

## 2. D-B/D-C 回归

D-B 继续暴露 audit-only/action-only/double ACK loss/split-brain/部分提交，
`PARTIAL_COMMIT_DETECTED` 与 repair R-B 标记并存；D-A 的内存 CAS 不用于
声称跨 store 原子性（FTV-022）。D-C outbox 仍非第二本 journal、不签发
grant，无 provider 合同的重投递被 AEV-023/FTV-023 语义阻断。

## 3. P5/P8/P9 跨平面

- P5：journal/reducer 零修改，事务与 repair 不产生 journal fact，
  AuditSeq 与 JournalSeq 命名空间仍不可转换；
- P8：PolicyDecision/EffectGrant/Receipt 类型不变，commit 不等于
  dispatch，STILL_UNKNOWN 不降级为 NOT_APPLIED；
- P9：StoreGeneration 与 ExecutionEpoch/RunOwnerGeneration 仍是不同类型，
  fence 在提交点重检，stale writer 失败关闭。

## 4. 允许的成熟度声明（8 项）

`COMMIT_AUTHORITY_FRESHNESS_MODEL_VERIFIED`、
`AUTHORITY_CAS_FENCE_INVARIANTS_VERIFIED`、
`REPAIR_TRANSACTION_CONSISTENCY_MODEL_VERIFIED`、
`REPAIR_ACK_RECOVERY_MODEL_VERIFIED`、`COMMITMENT_PRODUCER_PARSER_CLOSED`、
`DA_TRANSACTION_COMMIT_PRECONDITIONS_VERIFIED`、
`CRASH_RECOVERY_INVARIANTS_VERIFIED`、`RELEASE_SECURITY_SURFACE_TESTED`。

## 5. 禁止的成熟度声明（9 项）

`PRODUCTION_STORE_AUTHORITY_VERIFIED`、`PRODUCTION_DURABLE_LEDGER_VERIFIED`、
`DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED`、`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、
`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、`EXTERNAL_EXACTLY_ONCE_VERIFIED`、
`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、`RUNTIME_WIRE_FROZEN`、
`DURABLE_BACKEND_APPROVED`。治理四计数保持 0，发布状态 RELEASE_BLOCKED。
