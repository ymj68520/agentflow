# Audit Recorder 两条写路径与失败关闭（P18）

> **文档编号**：AF-RECORDER-GATES-P18@1
> **日期**：2026-11-06
> **机器投影**：`recorder-gates.draft.json`
> **真实测试**：`af-audit-runtime/tests/recorder_gate.rs`（8 测试）；故障矩阵 F01-F18 见 `repair-retention.draft.json`
> **纪律**：无生产 Durable Recorder；durable witness 仅 TEST_ONLY；UNAVAILABLE ≠ DENIED。

## 1. primary_evidence_sufficient（任务 §9.1）

适用于动作已具备充分 Primary Security Evidence 的情形：

1. 对应证据已可信成立（`PrimaryEvidenceRef` 通过 inventory + digest 校验）；
2. Audit 只是其历史投影；recorder 暂时不可用时返回 `ProjectionOutcome::RepairNeeded`，
   **Primary Evidence 不被修改、不被补齐叙事替代**；
3. 后续允许受控 repair/backfill，但 repair 不能制造授权事实（AUV-013）。

测试：recorder 离线后 stream 长度不变，恢复后由 repair 路径补投影。

## 2. pre_action_durable（任务 §9.2/§9.3）

适用于 break-glass、protected debugger、recovery capsule、privileged export 等高权限人工动作：

- 要求 `Durable Audit Evidence Commit` 先于动作开始；
- `AuditRecorder` 不可用 → `FAIL_CLOSED_OPERATIONALLY`（AUV-011），`protected_action_count` 严格为 0；
- Policy Deny → AUV-012，与可用性故障是**不同错误类别**（测试分别断言）；
- 当前仅有内存 TEST_ONLY durable witness，真实 `pre_action_durable` 资格保持 BLOCKED；
- 不开放真实高权限执行。

## 3. 确定性崩溃模型（任务 §9.4，无 sleep/网络/随机）

| CrashPoint | 提交状态 | 允许结果 | 禁止结果 |
|---|---|---|---|
| BeforeCommit | 无记录 | AUV-011，动作计数 0 | 动作启动 |
| AfterCommitBeforeAck | 记录已提交、ACK 丢失 | 同幂等键重投递返回同 seq | 双记录/双动作 |
| AfterAck | 完整提交 | 计数 +1 | — |

测试覆盖：无 PolicyDecision 时 audit 成功也不能执行（无证据引用直接 AUV-002）、
Policy Denied ≠ Recorder Unavailable、ACK 丢失重投递不产生不受控重复动作、stale authorization 由 CAS 拒绝。

## 4. 权威边界

Recorder 不持有 policy 评估权：`PreActionRequest.policy` 由外部 PDP 决定，recorder 只执行顺序与可用性闸门。
Audit 成功永远不能替代 Grant（cross-plane 守卫 AUV-002）；OwnerGeneration 变化不提供额外权限
（`cross_plane::takeover_preserves_audit_history`）。
