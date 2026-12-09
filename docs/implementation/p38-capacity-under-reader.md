# p38-10 Capacity Under Active Readers

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§10；P37 硬预算 4MiB/1MiB 索引/64MiB/128 文件/1000 事务。
- **previous_gap**：读者压力可能诱发强制历史删除。
- **implementation**：`classify_maintenance_access` + `classify_wait_outcome`
  区分 READER_ACTIVE/WRITER_ACTIVE/LOCK_IDENTITY_INVALID/CAPACITY_EXHAUSTED/
  MAINTENANCE_DEFERRED；压力路径 RQV-046 恒为禁止。
- **actual_test**：RC-01..RC-12、gate Q-11/Q-12。
- **evidence_level**：LOCAL_CAPACITY_FAILURE_VERIFIED。
- **residual_blocker**：1MiB 索引子上限独立于锁状态，物理 128 文件预算先绑定。
