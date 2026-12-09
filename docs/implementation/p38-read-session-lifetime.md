# p38-03 Read Session Lifetime

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：INV-P38-01/03，受保护读取必须有可验证生命周期。
- **previous_gap (GAP-P38-04)**：守卫可能在读取完成前释放。
- **implementation**：`VerifiedLocalReadSession` 拥有 guard；
  `VerifiedGenerationHandle` 只含解码后不可变值，无 `std::fs::File`；
  相位令牌 BEFORE_SHARED_LOCK..AFTER_READER_RELEASE 记录真实顺序。
- **actual_test**：RD-02/RD-08/RD-11/RD-15、RL-01/RL-02、FU-07。
- **evidence_level**：LOCAL_READER_WRITER_EXCLUSION_VERIFIED。
- **residual_blocker**：不可变视图在守卫释放后仍是真实历史值，但不声称当前权威。
