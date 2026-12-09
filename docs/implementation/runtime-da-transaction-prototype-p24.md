# P24 D-A 单权威内存事务原型（INV-P24-05）

> **文档编号**：AF-DA-TRANSACTION-P24@1
> **日期**：2026-11-07
> **机器投影**：`transaction-model.draft.json`
> **真实测试**：`tests/da_transaction.rs`（13 测试）、
> `af-spec/tests/authority_enforcement_transaction.rs`
> **纪律**：事务边界只在内存；不是第二个状态机，不是 durable backend。

## 1. 复用而非另起状态机

原型 `InMemoryTransactionBackend` 组合既有 P21/P23 组件：
`ActionTransitionStore`（所有权绑定后）、`ConsumptionLedger`、
密封 `ActionAdmissionPermit`、`VerifiedStoreOwnershipContext` 与
`TestStoreAuthorityRegistry`。没有新增工作流状态，也没有 journal 事件。

## 2. 八个事务状态

`TX_REQUEST_VALIDATED`、`TX_AUTHORITY_VERIFIED`、`TX_PREPARED`、
`TX_COMMIT_ATTEMPTED`、`TX_COMMITTED_IN_MODEL`、`TX_COMMIT_ACK_UNKNOWN`、
`TX_ABORTED`、`TX_RECOVERY_REQUIRED`。它们只描述模型事务，不进入
canonical journal。

## 3. 单提交原子状态集

一次提交在 clone-and-swap 的候选工作集上同时落六类事实：

1. proof consumption record；
2. permit consumption record（ConsumptionLedger）；
3. admission state；
4. action start intent（单逻辑 action 索引）；
5. CAS revision（TransitionRecord）；
6. owner fence / store generation。

任何校验失败都在替换工作集之前返回，外部观察不到部分状态
（AEV-018 用于 prepared/consumed 类中断）。

## 4. 确定性并发纪律（无 sleep）

- 两个观察到同一 expected CAS revision 的写者只有一个胜出，败者
  AEV-017，冲突计数可观测；
- 相同 transaction id 重放是幂等成功，不产生第二次启动；
- 同 action 冲突 intent / delivery id 变更 → AEV-017；
- owner takeover（TX11）使旧 fence 失败 AEV-006；
- stale generation（TX13/TX22）→ AEV-004；foreign ledger（TX14）→ AEV-005。

## 5. 24 个故障点映射

`TransactionFault::ALL` 恰好 24 项，`expected_diagnostic()` 给出稳定
AEV 代码；TX08（重复请求）是唯一无错误代码的幂等成功。映射覆盖
TX01..TX24，包括 authority 撤销（TX15/AEV-003）、permit 已消费
（TX16/AEV-018）、缺 audit binding（TX17）、错误 witness（TX18）、
UNKNOWN（TX19/AEV-021）、快照缺失（TX20/AEV-020）、易失丢失（TX21）、
provider idempotency 缺失（TX24/AEV-023）。

## 6. 成熟度边界

证据级别恒为 `DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED`；
`DURABLE_BACKEND_APPROVED` 无构造路径，过度主张由 AEV-024 拒绝。
15 字段 durable 合同候选的 BLOCKED 状态保持。
