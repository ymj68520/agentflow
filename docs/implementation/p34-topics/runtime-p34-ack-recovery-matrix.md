# P34 主题 9：CA-01..08 提交 ACK 恢复矩阵

`commit_ack_case_expectation` 把八个 ACK 场景固定为（场景，分类，可选 LCR）三元组：CA-01 提交前终止→
HISTORY_UNKNOWN 无诊断；CA-02 generation 存在但指针陈旧→PREPARED_NOT_PUBLISHED/LCR-019；CA-03 指针已换
最终 sync 未闭→SYNC_SEQUENCE_INCOMPLETE/LCR-020；CA-04 sync 完成 ACK 未发→PUBLISHED_ACK_UNKNOWN/LCR-017
（只允许查询式恢复，禁止自动重投）；CA-05 ACK 后终止→RECOVERED_COMMITTED_LOCAL；CA-06 同事务同材料重投→
同 RECOVERED_COMMITTED_LOCAL（幂等）；CA-07 同事务异材料→RECOVERY_CONFLICT；CA-08 fence 变更→
STALE_WRITER_EPOCH_REJECTED/LCR-033。缺失 ACK 不得推断为 not-applied（LCR-015 有专用拒绝函数）。
