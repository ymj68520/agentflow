# P21 准入原子性与 CAS 转移模型

> **文档编号**：AF-ADMISSION-ATOMICITY-P21@1
> **日期**：2026-11-06
> **机器投影**：`admission-protocol.draft.json`、`crash-atomicity.draft.json`
> **真实测试**：`tests/mandatory_gate.rs`（7）、`tests/admission_atomicity.rs`（10）
> **纪律**：INV-P21-03——proof 消费、准入决策与启动状态共享一致转移边界。

## 1. 状态链（任务 §8.1）

`PROOF_VALIDATED → CONSUMPTION_RESERVED → ADMISSION_GRANTED → TRANSITION_COMMITTED
→ START_AUTHORIZED → INVOCATION_STARTED → OUTCOME_OBSERVED/OUTCOME_UNKNOWN`。

每步状态所有者均为 `ActionTransitionStore`；`MandatoryActionGate::admit` 在单个
`&mut` 调用内完成 proof 登记与 CAS 提交，模型内不存在独立突变窗口。

## 2. CAS 语义（任务 §8.3）

- 每个 action_id 恰好一条 track，`cas_version` 从 1 单调递增；
- `cas(action, expected_version, next)` 比较失败即 MGV-009 并计入 `conflict_count`，
  失败不写状态、不增 transition_count；
- next 记录的 action_id 与目标不符 → MGV-010；
- 并发竞争（C10）确定性单胜者；冲突 intent（C11）MGV-007；
- 已提交状态不会被失败重试覆盖（clone-and-swap，无内部可变共享）。

## 3. 一致性反例（任务 §8.2 全部可检测）

| 不一致 | 检测点 |
|---|---|
| proof 已消费、动作记录未创建 | 消费与 CAS 同突变；失败则两侧均不落盘（MGV-009） |
| gate 已 admit、machine 未更新 | permit 与 track permit_id 双向核对（MGV-010） |
| machine 已启动、gate 无准入证据 | `consume_permit_for_start` 要求 track 存在且 permit 匹配 |
| 同 action 两条冲突轨迹 | 单 track + CAS version |
| 并发同 revision 双准入 | CAS 比较仅一胜 |
| takeover 后旧 owner 更新 | fence 字段参与比较（MGV-011） |
| audit 已提交但动作状态未知 | C07/C08 分类为 ADMISSION_INCOMPLETE |
| 启动后恢复只见旧快照 | C15 BLOCKED_UNTRUSTED_RECOVERY_STATE（MGV-014） |

## 4. 原子性声称边界（任务 §8.4）

唯一支持：`SINGLE_PROCESS_MODEL_ATOMICITY`。
恒定阻断：`CROSS_PROCESS_DURABLE_ATOMICITY`（MGV-019 守卫）、
`EXTERNAL_EFFECT_ATOMIC_COMMIT`；内存 CAS 不能证明跨库事务或外部 exactly-once。

## 5. Permit 消费

`consume_permit_for_start` 校验 permit/action/context 绑定后做 CAS；
同一 permit 二次消费 MGV-005，track 上是其他 permit 则 MGV-004；
`record_outcome` 推进 OUTCOME_*，UNKNOWN 为终结态直至对账证据到达。
