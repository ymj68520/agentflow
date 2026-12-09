# P29 Permit 重放与恢复（runtime-permit-replay-recovery）

> INTERNAL DRAFT。对应规范 §8，六态解释取代布尔成败。

## 1. 六态恢复词汇（`PermitRecoveryVerdict`）

| 态 | 触发条件 | 语义 |
|---|---|---|
| COMMITTED_IN_MODEL | 账本持有该身份的 consumption | 模型内已提交 |
| COMMIT_ACK_UNKNOWN | `ack_lost_view` 命中既有记录 | ACK 丢失，只查询不重放（PCV-029） |
| CONFLICT | 同身份冲突材料 | 冲突，禁止新事实 |
| RECOVERY_REQUIRED | ACK 丢失但账本无证据 | 需独立对账证据 |
| RECOVERY_VOLATILE_STATE_LOST | 账本整体销毁 | 旧状态不可在进程内重建（PCV-028） |
| OUTCOME_UNKNOWN | 普通恢复查询未命中 | 不得推断 NOT_APPLIED（PCV-027） |

## 2. PR-01..12 覆盖

- PR-01/02：任何 `verify` 失败在突变前返回，账本与 stream 无新增（全部负例测试断言零突变）。
- PR-03：成功消费可被 `consumption(append_identity)` 查询。
- PR-04：ACK 丢失走 `ack_lost_view`，禁止再执行。
- PR-05：同身份异材料 → PCV-024（CONFLICT）。
- PR-06：无账本证据重放 → PCV-026。
- PR-07：UNKNOWN 不降级为 NOT_APPLIED，TBV-025/PCV-027 双守卫。
- PR-08：`volatile_state_lost` 显式易失结论。
- PR-09：有 stream 记录无 consumption 事实时保持 UNKNOWN。
- PR-10：同身份同材料幂等返回同 seq。
- PR-11/12：六态 token 全部在 oracle F/G 组与 `p29_matrix` 中登记。

## 3. 与既有恢复机制的关系

- Repair ledger 的 `recovery_view` 与 R-B 部分提交标记保持不变；
- D-C outbox 仍不是第二本 journal；
- P27 七平面的 TBV-025/026 守卫继续有效，PCV 不替换 TBV。

## 4. 测试与证据

`operation_consumption::recovery_verdicts_distinguish_committed_ack_unknown_and_lost_state`、`release_runtime_surface::external_consumer_sees_six_recovery_interpretations`、`p29_matrix` 结构测试；oracle F 组 12 case、G 组 12 case。

## 5. 剩余阻断

无 durable ACK 通道；账本销毁后不能重建；跨进程恢复与精确一次语义仍 BLOCKED。
