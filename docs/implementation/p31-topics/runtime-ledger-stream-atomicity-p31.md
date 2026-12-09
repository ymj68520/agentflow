# P31 主题 3：Ledger / Stream 原子性

七个提交前故障阶段（ValidateRequest、ResolveAuthority、VerifyPermit、
PrepareCandidate、RecordConsumption、AppendRecord、PublishModelState）全部为
严格零变更：`release_p31_surface::sp02_to_sp05` 逐阶段断言
`stream_len()==0 && ledger().is_empty()`。ReturnAck 保留提交但不给 ACK，恢复仅
查询不重跑（sp10）。候选跨平面校验保证 consumption/record/两索引一致才允许交换
（TIV-001/002 词汇保留）。该原子性是 `Result::Err` 故障模型下的单进程模型结论。
