# p38-02 Reader Lock Identity

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：P35 `VerifiedLocalLockIdentity`（持有描述符 fstat 的 `(dev,inode)`）。
- **previous_gap (GAP-P38-07)**：reader 与 writer 可能绑定不同锁对象。
- **implementation**：reader guard 与 writer guard 都打开规范路径 `writer.lock`，
  取锁后立即比对描述符与路径 stat；`assert_same_lock_domain` 拒绝跨域协调（RQV-031）。
- **actual_test**：RD-09/RD-16、RQ-05、kernel_reader 单测、gate Q-04。
- **evidence_level**：LOCAL_READER_WRITER_EXCLUSION_VERIFIED。
- **residual_blocker**：advisory flock 只约束协议跟随者；`/proc/<pid>/fd`
  混淆路径不被采用，身份只来自 fstat。
