# p38-01 Reader Entry Inventory

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：P37 末受保护读取依赖调用方显式 pin；`LocalDurableTransactionStore::open`
  仅能引导当前头，维护内部 `load_v1_snapshot` 为 `pub(crate)`。
- **previous_gap (GAP-P38-01/02)**：无统一 reader guard；空 pin 集无法证明无读者。
- **implementation**：`kernel_reader::LocalKernelReaderGuard`（共享 flock）+
  `durable::VerifiedLocalReadSession`（唯一历史 generation 读取面）。
- **actual_test**：RD-01..RD-18、release probes #169..#180。
- **evidence_level**：LOCAL_READER_WRITER_EXCLUSION_VERIFIED / PRIVATE_BOUNDARY_COMPILE_VERIFIED。
- **residual_blocker**：同 UID 敌对代码绕过协议需 OS 强制访问控制。
