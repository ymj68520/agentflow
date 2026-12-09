# p38-07 Cross-Process Tests

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§7 要求独立进程、确定性屏障、无 sleep。
- **previous_gap**：P37 进程证据来自 tx/gc child，无读者角色。
- **implementation**：新增 `p38-reader-child`（shared-hold/probe、exclusive-probe、
  classify、head、read-gen、query、gc、dup-hold），stdin/stdout 行协议即屏障。
- **actual_test**：XP-01..XP-16（16 场景），oracle 54 个进程发现。
- **evidence_level**：LOCAL_CROSS_PROCESS_READER_OBSERVED。
- **residual_blocker**：受控 SIGKILL 仅在 `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 下真实执行。
