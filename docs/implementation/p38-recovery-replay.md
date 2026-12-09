# p38-11 Recovery and Replay Compatibility

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§11 禁止映射（READER_LOCK_ACQUIRED=>授权等）。
- **previous_gap**：读者协调可能改变事务语义。
- **implementation**：复用累积 V1 索引；同 Tx 同材料仍 ReplayedExisting、
  异材料仍 DTI-010、ACK UNKNOWN 不推断 NOT_APPLIED、读取不产生业务事实。
- **actual_test**：RR-01..RR-09、XP-13/14/15、gate Q-14/Q-15。
- **evidence_level**：LOCAL_READER_GC_QUIESCENCE_VERIFIED。
- **residual_blocker**：V0 头仍不隐式升级（RQV-020/DLV 边界）。
