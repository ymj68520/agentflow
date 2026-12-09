# P31 主题 7：恢复血缘

恢复八态保持：NOT_PREPARED、PREPARED_ONLY、COMMITTED_IN_MODEL、COMMIT_ACK_UNKNOWN、
CONFLICT、RECOVERY_REQUIRED、VOLATILE_STATE_LOST、OUTCOME_UNKNOWN。
`ProtectedAppendState::recover` 与 `TestCommitAuthority::commit_recovery_view`
对缺失平面给显式 UNKNOWN/lost 判定，不重建空状态。禁止推断链：追加⇒消费、消费⇒
事实、事实⇒witness、witness⇒准入、缺 ACK⇒NOT_APPLIED 均不成立。易失损失冒充持久
恢复被 TIV-026/LIV-028 拒绝；真实 durable recovery 为 UNVERIFIED。
