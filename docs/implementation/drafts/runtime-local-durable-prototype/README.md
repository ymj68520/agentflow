# runtime-local-durable-prototype（P33 第 25 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN / NOT PRODUCTION DURABLE
> 门禁命令：`spec-check local-durable-prototype-closure`

## 目录内容（10 文件）

- `local-durable-prototype-oracle.json`：独立 Python oracle 语料，160 case（A16 B16 C20 D20 E20 F18 G16 H14 I10 J10），
  77 RUNTIME（真实沙箱文件 I/O / 编解码 / 故障注入 / 损坏恢复）+ 83 STRUCTURAL（真实枚举/常量断言），
  全部 freeze BLOCKED，无 GOLDEN_FROZEN；生成器 `tools/local-durable-prototype-oracle.py`，`python3 -I` 可复现。
- 8 份 `.draft.json` 投影：machine-admission、sandbox-isolation、snapshot-format、commit-protocol、
  recovery-evidence、fault-injection、durability-capabilities、approval-readiness。
- 本 README。

## 关键机器属性（由 validator 与 Rust runner 执行，非声明）

- `local_file_store_implemented = true`，但仅限沙箱 `target/p33-local-durable/<run-id>/` 与 `target/p33-gate-sandbox/`。
- `ack_after_required_sync`：ACK 仅在 temp 写入→文件 sync→generation rename→目录 sync→pointer 写入/sync/rename→根目录 sync 全部完成后返回。
- `recovery_validates_integrity = true`：magic/version/length/digest/store identity/fence 全部重验，stream 哈希链重算。
- `corrupt_state_fails_closed = "REJECT"`，损坏/缺失产生九类显式 `LocalRecoveryVerdict`，绝不静默判 NOT_APPLIED。
- `power_loss_durability_verified = false`、`production_durable_backend_approved = false`。

## 证据等级（不合并为单一 PASS）

`STRUCTURAL_VERIFIED` / `IN_MEMORY_RUNTIME_VERIFIED` / `LOCAL_FILE_IO_OBSERVED` /
`LOCAL_SYNC_SEQUENCE_OBSERVED` / `LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED` /
`DETERMINISTIC_IO_FAULT_VERIFIED` / `REAL_CRASH_RECOVERY_UNVERIFIED` / `POWER_LOSS_DURABILITY_UNVERIFIED`。

历史 P18–P32 草稿与 oracle 字节不变；本目录为 P33 新增，投影由 `spec-check … export <kind>` 生成并经门禁字节比对。
