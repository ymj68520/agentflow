# P27 安全事实平面分离（INV-P27-04，CB-06..10）

> INTERNAL DRAFT。源码：`fact_separation.rs`。

## 1. 七个独立平面

1. `AUDIT_RECORD_COMMITTED`
2. `AUTHORIZATION_BINDING_VERIFIED`
3. `COMMIT_WITNESS_ISSUED`
4. `ADMISSION_COMMITTED`
5. `ACTION_START_RECORDED`
6. `PROVIDER_INVOCATION`
7. `OUTCOME_OBSERVED_OR_UNKNOWN`

每个 `SecurityFactRow` 必须携带独立证据引用；空引用以 TBV-026 拒绝。`SecurityFactTable` 不提供任何跨平面推断。

## 2. 三个推断守卫

| 守卫 | 禁止的推断 | 诊断 |
|---|---|---|
| `reject_audit_as_admission` | 有 audit 事实、无 admission 事实却声称已准入 | TBV-024 |
| `reject_unknown_as_not_applied` | UNKNOWN 结果被降级为 NOT_APPLIED | TBV-025 |
| `require_recovery_evidence` | 缺回执且无恢复证据时自动判定"未执行" | TBV-026 |

## 3. 与既有机制的关系

- P26 的四平面（audit/admission/invocation/outcome）被扩展为七平面，witness 与 binding 验证各自独立；
- ACK 丢失仍是查询路径（`commit_ack_loss_is_a_query_not_a_retry`），不触发重放；
- `VOLATILE_STATE_LOST` 与 `reject_unknown_as_not_applied` 共同保证"缺证据 ≠ 未发生"。

## 4. 证据与阻断

`security_fact_separation.rs` 6 项；G 组 oracle 10 case；P27-F24、T15。阻断：Provider UNKNOWN 在无外部 idempotency 合同时仍不可外部恢复；生产环境的平面证据需要 durable 存储。
