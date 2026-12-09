# p38-04 Shared/Exclusive Lock Contract

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：Linux flock 语义（python fcntl 独立探针确认 SH/SH 共存、EX 互斥）。
- **previous_gap**：P37 只有独占 writer 锁，无共享读者侧。
- **implementation**：`try_lock_shared` 取 LOCK_SH；多读者共存，独占
  `try_lock` 在任一共享锁持有时返回 WouldBlock（RQV-002/KLV-001）。
- **actual_test**：RD-03/RD-04/RD-05、XP-01..XP-04、gate Q-03/Q-05/Q-08。
- **evidence_level**：LOCAL_SHARED_LOCK_OBSERVED / LOCAL_CROSS_PROCESS_READER_OBSERVED。
- **residual_blocker**：无限读者导致的 writer 饥饿是接受的本地活性限制。
