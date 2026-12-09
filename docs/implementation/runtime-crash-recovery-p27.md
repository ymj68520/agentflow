# P27 崩溃/恢复事实（H 组，TBV-025/026）

> INTERNAL DRAFT。源码：`repair_transaction.rs`、`transaction.rs`、`fact_separation.rs`、`durable_prototype.rs`。

## 1. 模型内恢复

- **Repair**：`RepairTransactionLedger::recovery_view(identity)` 查询统一 committed 索引；未知身份返回 `VOLATILE_STATE_LOST`，不推断为未应用。
- **D-A 事务**：`InMemoryTransactionBackend::recovery_view`/`volatile_loss_view` 保持 P24 语义；ACK 丢失（Tx07）提交后返回 `CommitAckUnknown`，同 id 重放命中幂等返回而非重新执行。
- **单一 swap**：P27 把 repair 的 stream/registry 两个顺序赋值合并为 ledger 一次赋值，正常返回路径无中间可观察状态；失败候选被整体丢弃。

## 2. 诚实的能力边界

| 场景 | 模型行为 | 不能声称 |
|---|---|---|
| 进程内存销毁 | VOLATILE_STATE_LOST | durable 恢复 |
| 缺回执 | 要求恢复证据，否则 UNKNOWN（TBV-026） | NOT_APPLIED |
| Provider 结果未知 | 独立 OUTCOME 平面 | 从 audit/admission 推断 |
| R-B 独立所有者 | `REPAIR_PARTIAL_COMMIT_DETECTED`/`RECONCILIATION_REQUIRED` | 跨存储原子性 |
| D-C outbox | 独立结构，无 provider 合同则 redelivery 被 AEV-023 拒绝 | 第二本 journal |

## 3. 环境证据（fwq emergency_ro）

`PrototypeEnvironmentEvidence` 默认携带 `EmergencyRoObserved` 历史：当前挂载可写（`PrototypeMountState::Writable`）不抹除 P25 的 ext4 事件，crash/restart 资源行因此标 `ENVIRONMENT_EVIDENCE_MISSING`。本阶段不执行 fsync/rename 故障实验。

## 4. 证据

H 组 oracle 10 case；`repair_identity`/`da_transaction`/`closure_recovery` 回归；P27-T16 残余风险明确登记。
