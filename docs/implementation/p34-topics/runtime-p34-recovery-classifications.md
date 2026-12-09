# P34 主题 8：九类崩溃恢复分类

`LocalCrashRecoveryClassification` 九枚值，令牌分别为 `RECOVERED_COMMITTED_LOCAL`、
`PREPARED_NOT_PUBLISHED`、`PUBLISHED_ACK_UNKNOWN`、`SYNC_SEQUENCE_INCOMPLETE`、`RECOVERY_CORRUPTED`、
`RECOVERY_CONFLICT`、`RECOVERY_REQUIRED`、`HISTORY_UNKNOWN`、`VOLATILE_CLIENT_ACK_LOST`，
由 `classify_crash_recovery(verdict, CommitAckFacts, OrphanEvidence)` 纯函数分派，模型校验 Rule 3
固定全事实输入必须得到 `RECOVERED_COMMITTED_LOCAL`。九类与 P33 既有九个 `LocalRecoveryVerdict`
并存不替换；损坏输入走 LCR-023..030 而不进入分类，任何分类都不含"断电已恢复"语义。
