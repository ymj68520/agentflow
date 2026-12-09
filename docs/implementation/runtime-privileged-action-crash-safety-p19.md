# Privileged Action 状态机与 Crash-Safety（P19）

> **文档编号**：AF-ACTION-CRASH-P19@1
> **日期**：2026-11-06
> **机器投影**：`action-state-machine.draft.json`、`crash-safety.draft.json`（P19-F01..F16）
> **真实测试**：`af-audit-runtime/tests/action_machine.rs`（6 测试）；oracle ACT-01..05
> **纪律**：Audit Append 幂等 ≠ 外部动作 Exactly-once；无真实 Provider，只验证内部状态机与安全拒绝。

## 1. 两种幂等身份（任务 §6.1）

| 身份 | 类型 | 决定内容 |
|---|---|---|
| Audit Append Identity | stream 幂等键（裸字符串） | 是否重复写入同一条 Audit Record |
| Protected Action Identity | `ProtectedActionIdentity { action_id, delivery_id }` newtype | 逻辑高权限动作的生命周期 |

机器以 **action_id** 为键：redelivery 携带新 delivery_id 但命中同一逻辑动作。两个身份相同即 AHV-008（idempotency conflation）。

## 2. 十二状态生命周期（任务 §6.2）

`REQUEST_VALIDATED → AUTHORITY_VERIFIED → AUDIT_COMMIT_REQUIRED → AUDIT_COMMITTED_IN_MODEL →
ACTION_READY → ACTION_INVOCATION_STARTED → ACTION_OUTCOME_OBSERVED / ACTION_OUTCOME_UNKNOWN →
RECONCILIATION_REQUIRED → TERMINAL_CONFIRMED`，旁路 `REJECTED`（policy/authority 失败）与 `BLOCKED`（recorder 不可用）。

关键不变量：

- **提交审计成功 ≠ 外部动作已执行**：`AUDIT_COMMITTED_IN_MODEL` 后仍需经过 ACTION_READY/STARTED；
- **动作已发出但响应丢失 ≠ 未执行**：进入 `ACTION_OUTCOME_UNKNOWN`，不可自动转 NOT_APPLIED；
- UNKNOWN 与 RECONCILIATION_REQUIRED 的 `retry_forbidden()=true`，盲目重试返回 AHV-009；
- 终止态：TERMINAL_CONFIRMED / REJECTED / BLOCKED。

## 3. Action Start Gate 与双门禁（任务 §6.3/§7.3）

`DualGateVerdict { authority_sufficient, pre_action_durability_satisfied }` 独立计算，禁止合并为单个 `audit_ok`：

- `authority_sufficient = policy_permit && authority_resolved`（resolver 达到权威等级）；
- `pre_action_durability_satisfied`：pre_action_durable 路径要求 recorder 可用，primary_evidence_sufficient 路径不要求；
- 任一缺失：pre-action 动作不得启动；recorder 离线 → AHV-010（operational block），policy deny → REJECTED（AHV-012 类区分保留在 recorder 层）；
- 拒绝路径 `start_counter` 严格为 0（测试断言）。

生产资格仍 BLOCKED：durable witness 仅 TEST_ONLY（AHV-011 守卫其不可被冒充生产持久证据）。

## 4. Crash/ACK 矩阵（任务 §6.4/§7.4，对照故障矩阵）

| 场景 | 模型结果 | 禁止转换 |
|---|---|---|
| Before Audit Commit | 无记录、动作不启动 | 动作启动 |
| After Commit / Before ACK | 同幂等键 redelivery 返回同 seq | 双记录/双动作（F05） |
| After ACK / Before Action Start | ACTION_READY 保持 | 跳过权威检查 |
| After Start / Before Outcome | ACTION_OUTCOME_UNKNOWN | 自动重试（F06/F07，AHV-009） |
| Retry Same ActionId | 命中同 track，不新增 start | 第二次外部效果 |
| Retry Conflicting Material | 状态机拒绝冲突路径 | 以新 delivery 创造新逻辑动作 |
| Owner Takeover During UNKNOWN | UNKNOWN 保持（F08） | takeover 清除 UNKNOWN 或授予 effect |
| Authority Revoked Before Start | 拒绝/REJECTED | 旧 verdict 复用（F04） |

## 5. Exactly-once 声称纪律（任务 §6.6）

模型能证明的最高水平是 `MODEL_ACTION_DEDUPLICATION_VERIFIED`（同一 action_id 的 start_attempts 恒为 1）。
`EXTERNAL_EXACTLY_ONCE_UNVERIFIED` 是固定标记；`EXTERNAL_EXACTLY_ONCE_VERIFIED` 无构造路径，
任何真实外部 exactly-once 结论需要独立 Reconciliation Evidence 或幂等执行合同（后续阶段授权）。
