# p36-transaction-identity-inventory

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 14 字段逐入口清单

完整的 14 字段逐入口审计（entry_symbol / transaction_identity_source /
material_digest_source / physical_generation / logical_commit_identity /
previous_commit_lookup / duplicate_decision / conflict_decision /
persistent_index_owner / commit_boundary / recovery_source / actual_test /
evidence_level / disposition）见同目录上级文件：

`docs/implementation/P36-DURABLE-TRANSACTION-IDENTITY-INVENTORY.md`

该清单覆盖 14 个入口：V0 提交、V0 快照、`ProtectedAppendState::commit`、
`PermitConsumptionLedger`、内存幂等索引、`LocalRecoveryVerdict`、ACK 分类助手、
tk09/tk10、`DurableTransactionIndex`、`LocalDurableSnapshotV1`、
V1 幂等提交、`DurableTransactionQuery`、`p36-tx-child`、交叉验证/恢复血缘。

## 关键裁定摘要

- V0 入口（2.1–2.8）不承担持久去重合同，tk09/tk10 行为保留且仅作反例基线。
- V1 入口（2.9–2.14）是唯一持久事务事实来源；索引与状态在同一 V1 字节块发布。
- 每条 `actual_test` 均映射到可重跑的 `#[test]`、gate 判定或独立进程场景，
  无测试支撑的条件在矩阵中保持 STRUCTURAL + blocker，不虚标 RUNTIME。
- 六条禁止推断（§6.3）在 V1 代码路径无对应分支，并由 gate 28 决定性字段
  与 184-case oracle 双重机器执法。
