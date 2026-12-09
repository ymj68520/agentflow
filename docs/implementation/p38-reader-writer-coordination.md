# p38-06 Reader/Writer Coordination

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：INV-P38-02 单一排除域。
- **previous_gap (GAP-P38-03)**：读者与提交/GC 之间的竞态窗口。
- **implementation**：共享读者持锁时 writer/maintenance 非阻塞获取失败；
  读者释放后独占可获取；指针只在锁内咨询（RQV-024）。
- **actual_test**：RD-04..RD-07、RQ-08、RC-02、XP-02/XP-05/XP-10。
- **evidence_level**：LOCAL_READER_WRITER_EXCLUSION_VERIFIED。
- **residual_blocker**：无锁等待队列，只有确定的非阻塞重试/延迟语义。
