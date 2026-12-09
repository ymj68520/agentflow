# p38-09 File/Unlink Races

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§9 三种情形（路径未开即删、受保护读取、旧 FD 存活）。
- **previous_gap (GAP-P38-03/06)**：检查与打开之间的窗口、旧 FD 权威混淆。
- **implementation**：缺失 generation 显式 RQV-022 无回退；受保护读取全程持锁；
  unlink 后 held FD 可读但路径不可达，且永不呈现为当前头（RQV-051/052）。
- **actual_test**：FU-01..FU-08、gate Q-13。
- **evidence_level**：LOCAL_FILE_UNLINK_RACE_VERIFIED。
- **residual_blocker**：Linux unlink-inode 语义是本地观察，非事务保证。
