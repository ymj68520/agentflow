# p38-05 Maintenance Quiescence

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：INV-P38-04；P37 维护已要求独占 guard 与双次磁盘头确认。
- **previous_gap (GAP-P38-02)**：空 pin 集被误当作静止证据。
- **implementation**：`prove_reader_quiescence` 输出六谓词；独占锁获取本身
  即共享锁冲突的内核证据；`LocalHistoryMaintenance` 在 plan/execute 双边界
  重新取证并保存 `quiescence_evidence`。
- **actual_test**：RQ-01..RQ-12、gate Q-09/Q-10。
- **evidence_level**：LOCAL_READER_GC_QUIESCENCE_VERIFIED。
- **residual_blocker**：结构闭包（无不受保护读取面）由门 30 与探针共同保证。
