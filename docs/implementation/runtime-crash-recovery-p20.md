# P20 崩溃恢复模型与 P20 故障矩阵

> **文档编号**：AF-CRASH-RECOVERY-P20@1
> **日期**：2026-11-06
> **机器投影**：`crash-recovery.draft.json`
> **真实测试**：`tests/crash_recovery.rs`（8）、oracle D 组（11）
> **纪律**：16 个故障点全部为确定性进程内注入；无网络、睡眠、随机竞态或外部副作用。

## 1. 故障点 C1–C16（任务 §7.2）

| 点 | 场景 | 期望诊断 | 期望状态 |
|---|---|---|---|
| C1 | recorder 可用、未 append | PBV-008 | AUDIT_COMMIT_REQUIRED |
| C2 | append 已接受、未提交 | PBV-011 | AUDIT_APPEND_ACCEPTED_STAGED |
| C3 | 已提交、commit ACK 丢失 | 无（信息性） | COMMIT_LOST_ACK |
| C4 | ACK 已收、动作未启动 | 无（可启动） | ACTION_READY_AFTER_REVALIDATION |
| C5 | 已启动、结果未返回 | PBV-014 | ACTION_OUTCOME_UNKNOWN |
| C6 | 外部效果可能发生、outcome ACK 丢失 | PBV-014 | ACTION_OUTCOME_UNKNOWN |
| C7 | 同 action 新 delivery 重投递 | 无（信息性） | SAME_ACTION_TRACK_REDELIVERED |
| C8 | 同 action 不同 intent 材料 | PBV-015 | REDELIVERY_REJECTED |
| C9 | commit 后 owner 接管 | PBV-007 | FENCE_REVALIDATION_REQUIRED |
| C10 | UNKNOWN 期间 owner 接管 | PBV-014 | UNKNOWN_PRESERVED_AFTER_TAKEOVER |
| C11 | commit 与 start 间权威吊销 | PBV-006 | AUTHORITY_REVOKED |
| C12 | stale owner 继续动作 | PBV-007 | FENCE_REVALIDATION_REQUIRED |
| C13 | 同一 witness 用于第二动作 | PBV-010 | WITNESS_CROSS_ACTION_REJECTED |
| C14 | 恢复缺可信动作状态记录 | PBV-008 | ACTION_STATE_UNTRUSTED |
| C15 | 旧 commit 但操作要求变化 | PBV-005 | PROOF_REISSUE_REQUIRED |
| C16 | 对账证据不足 | PBV-014 | RECONCILIATION_REQUIRED |

每个判定同时给出 `forbidden_transition` 与 `recovery_requirement`；
`canonical_inputs()` 提供各点的确定性输入，`evaluate_recovery()` 纯函数求值。

## 2. 恢复规则（任务 §7.3）

- commit 后 ACK 丢失：以同一逻辑身份查询状态，幂等重投递，禁止第二个 commit/动作；
- 动作启动后无确认：保持 UNKNOWN，不得推断 NOT_APPLIED，等待独立对账证据；
- owner 接管不改写历史、不清除 UNKNOWN、不授予效果，新 owner 按同一证据规则重新签发
  proof/witness；
- 权威吊销/要求变更：fail-closed，重新解析/重新签发后才考虑启动。

## 3. P20-F01..F16 矩阵（任务 §17，11 属性）

`P20_FAULT_MATRIX` 16 行，每行含 fault_id、precondition、fault_point、authority_state、
commit_state、action_state、expected_verdict、forbidden_transition、recovery_requirement、
test_reference、oracle_reference。编号连续且全部以 `P20-` 前缀，与 P18 `F01-F18`、
P19 `P19-F01..F16` 零碰撞。

矩阵主题覆盖：跨 action/run/epoch/scope proof（F01-F04）、revision 失效（F05）、
伪造 witness（F06）、append 未提交（F07）、commit ACK 丢失（F08）、启动 ACK 丢失与
UNKNOWN（F09/F10）、owner 接管（F11）、策略吊销（F12）、head 误用（F13）、
hold 误用（F14）、incident 误用（F15）、模型提交冒充 durable（F16）。

## 4. exactly-once 边界

`start_counter == 1` 只证明模型内确定性去重；唯一可声称仍是
`MODEL_ACTION_DEDUPLICATION_VERIFIED`，`EXTERNAL_EXACTLY_ONCE_UNVERIFIED` 常量保持，
真实外部效果需要持久执行状态与独立对账合同（后续阶段输入）。
