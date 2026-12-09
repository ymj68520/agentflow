# P24 D-A 崩溃与 ACK 丢失恢复（spec §11/§12）

> **文档编号**：AF-DA-CRASH-RECOVERY-P24@1
> **日期**：2026-11-07
> **机器投影**：`crash-recovery.draft.json`
> **真实测试**：`tests/da_transaction.rs`、`tests/repair_issuer_provenance.rs`
> **纪律**：ACK 丢失只查询不重放；内存销毁诚实标记，禁止空 store 假装恢复。

## 1. Commit ACK 丢失（TX06/TX07/TX12）

模型提交已经发生但 ACK 丢失时，结果状态为 `TX_COMMIT_ACK_UNKNOWN` 且
`diagnostic = AEV-019`，附带 `TransactionRecoveryView`：

- `committed_in_model = true`，四类事实（proof/permit/admission/start intent）
  可按 transaction id 查询；
- 再次提交同一 transaction id 走幂等路径，返回已提交记录，不产生第二次
  action start；
- 禁止把 ACK 丢失推断成 NOT_APPLIED 后重新执行 invocation（AEV-019 守卫）。

## 2. 易失状态丢失（TX21）

后端完全销毁时，新空后端无法重建只存在于内存中的事实：

```text
InMemoryTransactionBackend::volatile_loss_view(id)
  → state TX_RECOVERY_REQUIRED，evidence_level = VOLATILE_STATE_LOST
```

- 未知 transaction id 的 `recovery_view` 同样返回不可信恢复态，而不是
  “未发生”；
- 只有显式 `TEST_ONLY_RECOVERY_SNAPSHOT` 来源的输入才能参与测试恢复，
  生产恢复合同仍缺失（AEV-020）。

## 3. UNKNOWN 与重试（TX19）

OUTCOME_UNKNOWN 的 action 禁止盲重试：事务入口在 UNKNOWN 轨道上直接
AEV-021，恢复要求 reconciliation 证据；P21 的
`RecoveryClassification::blind_retry_allowed` 只在 KNOWN_NOT_STARTED
时为真，语义保持一致。

## 4. 恢复快照缺失/过期（TX20/TX22）

- 恢复快照缺失 → AEV-020（不可信事务状态）；
- 用过期快照恢复 → AEV-004（stale generation），与 store generation
  过期共用诊断，强制重新走权威校验。

## 5. 与既有恢复模型的关系

P21 的 18 个 `AtomicityFault` 与 P22 的四平面事实不重编号；P24 的
`TransactionFault` 是新增独立序列（TX01..TX24）。ACK 分类仍区分
AuditCommitAck、AdmissionCommitAck、ActionStartAck、ProviderInvocationAck，
跨平面推断继续被阻断。
