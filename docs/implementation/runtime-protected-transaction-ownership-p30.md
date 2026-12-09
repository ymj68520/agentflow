# P30 受保护事务状态所有权（runtime-protected-transaction-ownership）

> INTERNAL DRAFT / NON-NORMATIVE / NOT WIRE / NOT GOLDEN
> 证据等级：MODEL_VERIFIED（单进程模型）；RELEASE_BLOCKED。

## 1. 所有权拓扑

P30 把 P29 的两个独立可变平面（`PermitConsumptionLedger` 与 `AuditStream`、
`TestCommitAuthority` 的四个散列结构）收敛为两个单一所有者：

1. **追加平面**：`ProtectedAppendTransactionCoordinator` 同时拥有 stream 与
   consumption ledger，内部通过 `publish_protected_append` 在克隆候选上完成
   消费暂存与受保护追加，最后单次发布（swap）。
2. **提交平面**：`TestCommitAuthority` 的全部可变字段并入私有
   `CommitAuthorityWorkingSet`（facts、generation、staged、fact_domains、
   protected_index、transaction_index），受保护提交在候选工作集上构造并验证后
   一次 swap。

`RepairTransactionLedger`（P26/P27）与
`InMemoryTransactionBackend`（P24/P25）原本就是单聚合 clone-and-swap 模式，
P30 不替换、不复制，仅作为参考范式。

## 2. 唯一算法与迁移

- 公开 `PermitConsumptionLedger::consume_and_append` 保留 P29 签名与 PCV 语义，
  实现委托给统一驱动；recorder（pre-action）与 correction 路径因此自动共享同一
  发布边界，无需额外接线。
- 机械 `AuditStream::append_protected` 保持 `pub(crate)`，外部只能走协调器。
- `TestCommitAuthority::commit_authorization_record` 签名收紧：裸
  `current_revision: u64` 改为 `(&TestAuthoritySourceRegistry, &Handle, injection)`，
  迁移面见 `runtime-p30-compatibility-readiness-p30.md`。

## 3. 证据

- 调用图与故障点：`p30-transaction-state-ownership-inventory.md`（TSO-01..17）。
- 反例：`tests/protected_transaction.rs`（12）、
  `src/protected_transaction.rs` 单元测试（6）。
- 全工作区 1928 测试通过，无半事务可观察状态。
