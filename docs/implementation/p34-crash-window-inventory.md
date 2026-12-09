# P34-CRASH-WINDOW-INVENTORY@1

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应受控崩溃恢复阶段（gate 26 `local-crash-recovery-fencing`）spec §4。
> 每行均来自对 P33 `LocalFileTransactionStorePrototype::commit` 真实源码的审计，
> 而非假定的理想序列；Rust 单一事实源为
> `af_audit_runtime::durable::crash::inventory::crash_window_inventory()`，
> 模型校验 Rule 5 固定断言 10 行。

## 1. 五个文件系统合同令牌（spec §4.2，不可互相推断）

| token | 含义 |
|---|---|
| `ATOMIC_NAMESPACE_REPLACEMENT` | POSIX rename 原子替换目录项；不蕴含文件数据或目录项持久性 |
| `FILE_DATA_SYNC_COMPLETED` | 数据文件 `fsync`/`sync_all` 已返回 |
| `DIRECTORY_ENTRY_SYNC_COMPLETED` | 目录 fd 的 `fsync` 已返回 |
| `APPLICATION_COMMIT_ACK_RETURNED` | 应用层本地提交 ACK 已返回 |
| `POWER_LOSS_RECOVERY_VERIFIED` | 真实断电恢复——本实验**从不**声明 |

## 2. 十阶段崩溃窗口（与 `commit()` 同序）

| # | stage | 文件系统操作 | pointer 已发布 | ACK 可见 | 新进程可达恢复判定 | 证据等级 |
|---:|---|---|:---:|:---:|---|---|
| 1 | `candidate_encode` | 内存内 `LocalDurableSnapshotV0::encode`（无 I/O） | 否 | 无 | NOT_COMMITTED_WITH_EVIDENCE | CONTROLLED_CHILD_TERMINATION_OBSERVED |
| 2 | `temp_file_write` | `File::create(tmp/gen-N.tmp)` + `write_all` | 否 | 无 | PREPARED_ONLY（孤儿 temp 永非提交事实） | CONTROLLED_CHILD_TERMINATION_OBSERVED |
| 3 | `file_sync` | temp fd `sync_all()` | 否 | 无 | PREPARED_ONLY（sync 的 temp 仍无 generations/ 项） | LOCAL_SYNC_SEQUENCE_OBSERVED |
| 4 | `generation_rename` | rename 到 `generations/gen-N.snap`；已存在目标拒绝 | 否 | 无 | PREPARED_ONLY（孤儿 generation 不能自晋升） | CONTROLLED_CHILD_TERMINATION_OBSERVED |
| 5 | `generation_dir_sync` | generation 目录 `sync_all()` | 否 | 无 | PREPARED_ONLY（孤儿 generation） | LOCAL_SYNC_SEQUENCE_OBSERVED |
| 6 | `pointer_candidate_write` | 私有的 `tmp/commit.pointer` 写入 | 否 | 无 | 旧指针仍权威 | LOCAL_FILE_IO_OBSERVED |
| 7 | `pointer_candidate_sync` | 指针候选 `sync_all()` | 否 | 无 | 旧指针仍权威（sync 不等于发布） | LOCAL_SYNC_SEQUENCE_OBSERVED |
| 8 | `pointer_rename` | 原子 rename 为 `commit.pointer` | **是** | 未返回 | COMMITTED 但带 sync 不确定性（SYNC_SEQUENCE_INCOMPLETE） | CONTROLLED_CHILD_TERMINATION_OBSERVED |
| 9 | `final_directory_sync` | 根目录 `sync_all()` | 是 | 未返回 | COMMITTED；ACK 仍可能未知 | LOCAL_SYNC_SEQUENCE_OBSERVED |
| 10 | `ack_return` | 进程内收据构造并返回 | 是 | LOCAL_COMMIT_ACK_RETURNED | COMMITTED（ACK 易失，客户端被杀不影响已持久提交） | CONTROLLED_CHILD_RECOVERY_OBSERVED |

## 3. 阶段到屏障的映射（`stage_to_barriers`，9 对 / 15 个唯一屏障）

`temp_file_write`(BEFORE/AFTER_TEMP_WRITE)、`file_sync`(BEFORE/AFTER_FILE_SYNC)、
`generation_rename`(BEFORE/AFTER_GENERATION_RENAME)、`generation_dir_sync`(AFTER_GENERATION_RENAME→
AFTER_GENERATION_DIR_SYNC)、`pointer_candidate_write`(→AFTER_POINTER_WRITE)、
`pointer_candidate_sync`(→AFTER_POINTER_FILE_SYNC)、`pointer_rename`(BEFORE/AFTER_POINTER_RENAME)、
`final_directory_sync`(BEFORE/AFTER_FINAL_DIRECTORY_SYNC)、`ack_return`(BEFORE_ACK→AFTER_ACK_OBSERVED)。
`candidate_encode` 为纯内存阶段，不装屏障。

## 4. 实验边界（非声明）

- 受控 `SIGKILL` 只能在屏障点观察上述十阶段的进程终止后果，**不能**映射为断电、宿主文件系统崩溃或
  生产持久性；任何把终止证据提升为 power-loss 结论的路径发射 LCR `ChildKillClaimedAsPowerLoss`。
- 阶段 1–7 终止绝不产生已提交事实；阶段 8 的原子命名空间替换不蕴含目录项持久性；只有阶段 10 的 ACK
  承载本地提交合同，且 ACK 丢失走 CA-04 查询式恢复（LCR-017），禁止自动重投。
- 本清单的证据等级与 `local-crash-recovery-oracle.json`（168 例，全部 BLOCKED）及八份 INTERNAL_DRAFT
  投影一致；生产持久后端准入不在本阶段授权范围。
