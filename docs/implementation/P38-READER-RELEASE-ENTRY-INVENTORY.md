# P38 Reader Release-Entry Inventory — 受保护读取面审计

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN
> 授权：AF-PHASE-P38-EXECUTION@1 §3.1/§3.3
> 审计对象：`af-audit-runtime` 中所有 Release 可达、且可能读取可回收
> generation 文件的入口。每个入口记录 §3.2 的 15 个字段。

## 0. 审计方法与结论

审计覆盖三类符号来源：(1) `durable/mod.rs` 的 `pub use` 导出；
(2) `pub mod kernel_reader` / `pub mod kernel_writer` 的公开类型；
(3) `LocalDurableTransactionStore` / `LocalFileTransactionStorePrototype`
的 `pub fn` 方法。判定原则：**只有
`VerifiedLocalReadSession` 能打开任意历史 generation，且它在触碰任何
存储路径前先持有共享 `flock`。**

### GAP-P38-01..07 处置总表

| Gap | 初始状态（P37 末） | P38 处置 | 闭合证据 |
|---|---|---|---|
| GAP-P38-01 无守卫读取 | SUSPECTED：无统一 reader guard，依赖调用方 pin | CONFIRMED→CLOSED：新增 `LocalKernelReaderGuard`，唯一历史读取面 `VerifiedLocalReadSession` 强制持锁 | RD-01、RQV-008、探针 #171/#175 |
| GAP-P38-02 漏报 pin | SUSPECTED：空 pin 集无法证明无读者 | CLOSED：静止性改由内核独占锁证明，pin 退化为辅助（RQV-029） | RQ-06、gate Q-09 |
| GAP-P38-03 打开/GC 竞态 | SUSPECTED：存在检查与打开之间的窗口 | CLOSED：锁先于任何路径检查；缺失 generation 显式 RQV-022 无回退 | FU-01、RD-14 |
| GAP-P38-04 守卫提前释放 | SUSPECTED：无 RAII 生命周期约束 | CLOSED：session 拥有 guard 全程；release 后 RQV-005；无原始 File 逃逸 | RL-01/RL-02、探针 #170/#177 |
| GAP-P38-05 未知读者归属 | SUSPECTED：跨 run 读者无身份校验 | CLOSED：`ReaderLockRecord` 校验 store/owner/scope/pid 后才取锁 | RD-10、RQV-006/007/016 |
| GAP-P38-06 守卫提前结束后的延迟读取 | SUSPECTED：旧 FD 可能被当作当前权威 | CLOSED：句柄只拥有不可变解码值；旧 FD 永不呈现为当前头（RQV-051/052） | FU-03/FU-06/FU-07 |
| GAP-P38-07 锁身份分裂 | SUSPECTED：reader/writer 可能绑定不同锁对象 | CLOSED：两者打开同一 `writer.lock` 并比对 `(dev,inode)`（RQV-014/031） | RD-16、RQ-05 |

---

## 1. 入口清单（§3.2 十五字段）

### E-01 `VerifiedLocalReadSession::read_current_head`

| 字段 | 值 |
|---|---|
| symbol | `durable::VerifiedLocalReadSession::read_current_head` |
| visibility | pub（经 `durable/mod.rs` 重导出） |
| release_reachable | 是 |
| generation_source | 锁内读取权威指针解析的当前头 |
| lock_required | 是，构造时即取共享 flock |
| lock_object_identity | `writer.lock` 的持有描述符 `(dev,inode)` |
| reader_lifetime | session 拥有 guard，覆盖完整读取 |
| disk_head_validation | 指针→快照→索引/载荷交叉验证 |
| path_reopen_behavior | 不重开路径；全量解码后只返回不可变值 |
| read_target | 当前权威头 |
| pin_required | 否（锁即权威） |
| unprotected_success | 无（RQV-008 fail-closed 入口） |
| actual_test | RD-02/RD-11/RD-12，gate Q-06 |
| disposition | PROTECTED |
| evidence_level | LOCAL_READER_WRITER_EXCLUSION_VERIFIED |

### E-02 `VerifiedLocalReadSession::read_generation`

| 字段 | 值 |
|---|---|
| symbol | `VerifiedLocalReadSession::read_generation` |
| visibility | pub |
| release_reachable | 是 |
| generation_source | 显式入参 generation |
| lock_required | 是 |
| lock_object_identity | 同一 `writer.lock` `(dev,inode)` |
| reader_lifetime | guard 覆盖打开、身份捕获、读取、解码全程 |
| disk_head_validation | 存在性→V1 解码→索引交叉验证 |
| path_reopen_behavior | 缺失即 RQV-022，绝不回退当前头或重建文件 |
| read_target | 任意历史 generation（唯一可达面） |
| pin_required | 否 |
| unprotected_success | 无 |
| actual_test | RD-14、FU-01/FU-04/FU-05，gate Q-13 |
| disposition | PROTECTED |
| evidence_level | LOCAL_FILE_UNLINK_RACE_VERIFIED |

### E-03 `VerifiedLocalReadSession::query_transaction`

| 字段 | 值 |
|---|---|
| symbol | `VerifiedLocalReadSession::query_transaction` |
| visibility | pub |
| release_reachable | 是 |
| generation_source | 每次重新做受保护头读 |
| lock_required | 是 |
| lock_object_identity | 同一锁对象 |
| reader_lifetime | guard 覆盖查询 |
| disk_head_validation | 复用头读完整验证 |
| path_reopen_behavior | 无路径句柄暴露 |
| read_target | 头索引中的事务条目 |
| pin_required | 否 |
| unprotected_success | 无；未知身份只返回 HistoryUnknown |
| actual_test | RR-05/RR-09、XP-14，gate Q-15 |
| disposition | PROTECTED |
| evidence_level | LOCAL_READER_WRITER_EXCLUSION_VERIFIED |

### E-04 `LocalDurableTransactionStore::open`（V1 恢复）

| 字段 | 值 |
|---|---|
| symbol | `durable::LocalDurableTransactionStore::open` |
| visibility | pub |
| release_reachable | 是 |
| generation_source | 仅当前权威头（引导路径） |
| lock_required | 否（当前头引导，不打开任意历史代） |
| lock_object_identity | 不适用 |
| reader_lifetime | 一次性恢复，返回自有 store 句柄 |
| disk_head_validation | V1 魔术、摘要、索引交叉验证 |
| path_reopen_behavior | 只读指针命名的当前头 |
| read_target | 当前头；**无法指定历史 generation** |
| pin_required | 否 |
| unprotected_success | 不适用：不触及可回收历史代 |
| actual_test | RD-01、RR-06、FU-08 |
| disposition | BOOTSTRAP_ONLY（非历史读取面） |
| evidence_level | LOCAL_REPLAY_AFTER_GC_VERIFIED |

### E-05 `LocalFileTransactionStorePrototype::open`（V0 遗留）

| 字段 | 值 |
|---|---|
| symbol | `durable::LocalFileTransactionStorePrototype::open` |
| visibility | pub |
| release_reachable | 是 |
| generation_source | 仅 V0 当前头 |
| lock_required | 否 |
| lock_object_identity | 不适用 |
| reader_lifetime | 一次性恢复 |
| disk_head_validation | V0 帧校验 |
| path_reopen_behavior | 不解析历史代 |
| read_target | V0 头；无隐式迁移 |
| pin_required | 否 |
| unprotected_success | 不适用 |
| actual_test | RR-06（V0 不升级不回收） |
| disposition | LEGACY_BOOTSTRAP_ONLY |
| evidence_level | STRUCTURAL_VERIFIED |

### E-06 `LocalKernelReaderGuard::acquire / try_acquire`

| 字段 | 值 |
|---|---|
| symbol | `kernel_reader::LocalKernelReaderGuard::{acquire,try_acquire}` |
| visibility | pub |
| release_reachable | 是（守卫本身，不直接读 generation） |
| generation_source | 无 |
| lock_required | 产物即共享锁本身 |
| lock_object_identity | 与 writer 同一 `writer.lock`，`(dev,inode)` 双校验 |
| reader_lifetime | RAII，Drop 释放 |
| disk_head_validation | 不适用 |
| path_reopen_behavior | 不打开 generation |
| read_target | 无 |
| pin_required | 否 |
| unprotected_success | 无；竞争返回 RQV-002 |
| actual_test | kernel_reader 单测、RD-03、XP-01 |
| disposition | PROTECTIVE_PRIMITIVE |
| evidence_level | LOCAL_SHARED_LOCK_OBSERVED |

### E-07 维护/回滚/容量模块的内部读取

| 字段 | 值 |
|---|---|
| symbol | `durable::{retention,rollback,capacity,quiescence}` 内部函数 |
| visibility | 私有模块（`mod retention;` 等），仅 `pub(crate)` 项 |
| release_reachable | 否 |
| generation_source | 内部头/快照加载 |
| lock_required | 维护路径强制独占 writer guard |
| lock_object_identity | 同一锁对象 |
| reader_lifetime | 调用期内 |
| disk_head_validation | 完整 V1 验证 |
| path_reopen_behavior | 不暴露句柄 |
| read_target | 服务于维护判定 |
| pin_required | 维护入参保留（兼容 P37） |
| unprotected_success | 外部不可达；探针 #171/#172 证明模块私有 |
| actual_test | RQ-01..RQ-12、探针 #169..#180 |
| disposition | ENCAPSULATED |
| evidence_level | PRIVATE_BOUNDARY_COMPILE_VERIFIED |

## 2. 闭包论证

1. **唯一历史读取面**：grep 全仓，能按 generation 打开
   `generations/gen-N.snap` 的 Release 可达符号只有
   `VerifiedLocalReadSession::read_generation`；`load_v1_snapshot`
   为 `pub(crate)`，外部不可命名（探针 #161 同族封闭性，P38 探针 #171）。
2. **锁先于路径**：`open()` 在任何指针/快照访问前完成
   `try_lock_shared`；不存在“先无锁读指针、加锁后再信任”的分支（RD-11 阶段序）。
3. **无描述符逃逸**：`VerifiedGenerationHandle` 只持有解码后的
   `LocalDurableSnapshotV1` 与只读视图，不含 `std::fs::File`；
   探针 #173/#177 证明私有字段与原始描述符访问器不可达。
4. **不可达即无成功**：门 30 决定性字段
   `unprotected_release_reader_success_entries = 0` 由
   `attempt_unprotected_read` 恒返回 RQV-008 与 180 探针共同支撑。
