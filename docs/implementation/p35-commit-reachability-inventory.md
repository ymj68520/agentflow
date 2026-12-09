# P35 受保护文件提交可达性清点（Final Commit Reachability Inventory）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-FINAL-CONTINUATION@1 §1。结论逐条来自源码与真实测试，
> 成功入口全部可在本机复核；不把"可命名类型"等同于"可成功调用"。

## 1. 清点口径

- **受保护文件提交**：会创建 `generations/gen-N.snap` 或原子替换 `commit.pointer` 的公开入口。
- 全仓 grep 确认，写入这两个对象的代码只存在于
  `crates/af-audit-runtime/src/durable/store.rs` 与
  `crates/af-audit-runtime/src/durable/crash/store.rs`；
  `repair_transaction.rs`、`protected_transaction.rs`、`storage_contract.rs`
  的 `commit` 全部是纯内存结构，无任何 `fs::write/rename/File::create/sync_all`。
- `af-audit-runtime` 的 `Cargo.toml` **没有 `[features]` 段**，
  因此不存在 `--all-features` 才出现的额外测试辅助提交入口。
- 所有 P35 实验沙箱位于 `target/p35-local-writer/<run-id>/`，不使用 `/tmp`。

## 2. 逐条入口登记（§1.1 十属性）

### E-1 `LocalFileTransactionStorePrototype::commit(&mut self, state, tx)`（P33 旧入口）

| 属性 | 实测结论 |
|---|---|
| release_reachability | public，外部 crate 可编译调用（Option B：保留符号） |
| kernel_guard_required | 不接受 guard 参数；函数体无条件 `Err(DLV::SandboxSingleWriterViolation)`（DLV-006） |
| guard_currently_held | N/A——不存在成功路径，不检查也不使用任何 guard |
| lock_file_identity | 不触碰 `writer.lock` |
| store_identity | 不读取，失败先于一切文件工作 |
| writer_epoch | 不读取 |
| pointer_revision | 不读取 |
| commit_boundary | 无边界发生：不生成 generation、不移动 pointer、无 receipt |
| actual_test | `cl01_guardless_commit_fails_closed_without_side_effects`、`cl08_release_write_surface_inventory`、`sc10_every_protected_file_commit_success_requires_guard`、`sc07`（恢复后旧入口仍拒绝） |
| disposition | **FAIL_CLOSED / 无 guardless 成功路径** |

### E-2 `LocalFileTransactionStorePrototype::commit_with_kernel_guard(&mut self, guard, state, tx)`（唯一常规成功入口）

| 属性 | 实测结论 |
|---|---|
| release_reachability | public |
| kernel_guard_required | 是，`&LocalKernelWriterGuard` 为强制类型参数；该类型字段全部私有，外部只能经 `acquire()`（真实 `flock LOCK_EX\|LOCK_NB` + 身份校验）构造，无法伪造 |
| guard_currently_held | `validate_commit` 首检 `released == false && file.is_some()`，否则 KLV `LockDescriptorNotHeld`（SC-01/KL-09） |
| lock_file_identity | 双重校验：入口 `revalidate_identity()`（held-fd 与 path 的 `(dev,inode)` 必须一致）；pointer rename 前再次 `revalidate_identity()`（Validation B，store.rs:468） |
| store_identity | guard 记录的 store 必须等于本 store，否则 KLV `KernelForeignStoreIdentity`（SC-02） |
| writer_epoch | `record.writer_epoch >= store.owner_fence`，否则 KLV `KernelStaleWriterEpoch`（CL-04/KL-05/KL-11/SC-05） |
| pointer_revision | expected 与 current revision 必须相等，否则 KLV `KernelPointer/ExpectedRevisionMismatch`（CL-03/KL-10/KL-13/SC-06）；独占 flock 保证两次校验之间无活漂移窗口 |
| commit_boundary | 完整 P33 write→fsync→rename→dir-sync→pointer→dir-sync→ACK 序列，编码与 P33 字节一致（语料 MD5 未变） |
| actual_test | CL-01..08、KL-11..13、SC-01..10（`tests/p35_commit_linearization.rs`、`tests/p35_commit_reachability.rs`），P33 160/160 门回归 |
| disposition | **唯一受保护成功路径，持锁为必要条件** |

### E-3 `BarrierControlledTransactionStore::commit_barriered(..., guard, kernel_guard, expected_revision, controller)`（受控崩溃实验入口）

| 属性 | 实测结论 |
|---|---|
| release_reachability | 类型与方法路径 public，但成功调用必须同时提供 `LocalSingleWriterGuard` 与 `LocalKernelWriterGuard` 两个强制参数，二者均无私有构造旁路 |
| kernel_guard_required | 是。Validation A 先跑 P34 record guard 的 `validate_commit`，再跑 kernel guard 的 `validate_commit`（映射 LCR `WriterLockHeld`）；pointer rename 前第二次 `revalidate_identity()` |
| guard_currently_held | 同 E-2，释放后的 guard 直接 KLV `LockDescriptorNotHeld` |
| lock_file_identity | 同 E-2 双重 `(dev,inode)` 校验 |
| store_identity | 两个 guard 都对 `self.store_identity` 校验 |
| writer_epoch | P34 epoch fence + P35 kernel fence 双重检查 |
| pointer_revision | `expected_revision` 对 `self.state_revision` 双向校验 |
| commit_boundary | P34 phase barrier 注入点 + P33 落盘序列；仅由 `durable/crash/child.rs` 监督子进程调用（两处 call site 均在取得 kernel guard 之后） |
| actual_test | P34 门 168/168、`p35_kernel_writer_process.rs`（kl02/03/15/16 跨进程，kl04 显式 env 门控真实终止）、`runtime_local_crash_recovery/oracle.rs` 的 `commit_p33` 已迁移为先取 kernel guard |
| disposition | **双 guard 强制；无 guardless 变体** |

### E-4 恢复后后续提交（`LocalFileTransactionStorePrototype::open` → 再写）

| 属性 | 实测结论 |
|---|---|
| release_reachability | `open` 为只读恢复入口，public，不取锁也不写任何文件（SC-08 实证持锁期间亦可并发只读） |
| kernel_guard_required | 恢复本身不需要；恢复**之后**的任何写入仍必须重新 `acquire` 并走 E-2 |
| actual_test | `sc07_recovered_store_without_relock_cannot_write`：open 成功后旧入口仍 DLV-006，重新取锁后提交得到 generation 2（单调） |
| disposition | **恢复不授予写资格；重锁是唯一再写路径** |

### E-5 同事务幂等/重投

| 属性 | 实测结论 |
|---|---|
| 事实 | 本 LOCAL_PROTOTYPE 不做事务 ID 去重：相同材料重投生成新的单调 generation，恢复始终指向最新 pointer（`kl12_same_material_resubmit_is_monotonic`，generation 1→2） |
| disposition | 幂等判定属调用方协议层职责；store 层保证的是**单调与可恢复**，不声称 exactly-once（`EXTERNAL_EXACTLY_ONCE = BLOCKED` 不变） |

### E-6 Writer Takeover 后提交

| 属性 | 实测结论 |
|---|---|
| 事实 | takeover 体现为 store fence 前进；旧 epoch guard 在入口即被 KLV `KernelStaleWriterEpoch` 拒绝（SC-05/KL-11），新 epoch guard 正常提交，generation 不回退 |
| disposition | **fence 失败关闭，不重置 generation** |

### E-7 纯内存 commit（范围外清点，不重锁）

| 入口 | 文件 I/O | P35 处置 |
|---|---|---|
| `ProtectedAppendState::commit`（protected_transaction.rs 两处） | 无 | OUT_OF_SCOPE_IN_MEMORY |
| `RepairTransactionLedger::commit` / `RepairTransactionStage::commit` | 无 | OUT_OF_SCOPE_IN_MEMORY |
| `storage_contract.rs` 内存 store 的 `commit`（trait + 内存实现） | 无 | OUT_OF_SCOPE_IN_MEMORY |

## 3. SC-01..SC-10 负例结论（§1.2）

| Case | 场景 | 实际裁定 | 测试 |
|---|---|---|---|
| SC-01 | acquire 后显式 `release()` 再提交 | DLV-006；guard 自查 KLV `LockDescriptorNotHeld` | `sc01` |
| SC-02 | 持锁但 store identity 不匹配 | DLV-006；KLV `KernelForeignStoreIdentity` | `sc02` |
| SC-03 | 同 store 路径别名（symlink/`.`） | 同一 `(dev,inode)`，正常提交 generation 1 | `sc03`、KL-06 |
| SC-04 | lock 文件被替换后再提交 | DLV-006，无 pointer | `sc04`、CL-02、KL-07/08 |
| SC-05 | takeover 后旧 epoch 提交 | DLV-006；KLV `KernelStaleWriterEpoch` | `sc05` |
| SC-06 | 候选准备后 pointer revision 变化 | KLV revision mismatch；活漂移由独占 flock 结构性排除 | `sc06`、KL-10 |
| SC-07 | 恢复成功但未重锁即写 | 旧入口 DLV-006；重锁后 generation 2 | `sc07` |
| SC-08 | 只读幂等查询 | 无需锁、零写入、与持锁 writer 可并发 | `sc08` |
| SC-09 | 持锁对象意外失效（unlink+重建） | `exclusive_confirmed` 仍为 true 但身份校验失败，DLV-006 | `sc09` |
| SC-10 | 全表面清点 | guardless 成功条目 = 0；仅 E-2/E-3 可成功 | `sc10`、CL-08 |

**关键事实（SC-09）**：持有 Rust guard 对象 ≠ 仍持有有效锁资格。flock 仍绑定在旧 inode 的 fd 上，
但路径对象已被替换；正是提交点的 `(dev,inode)` 身份重验挡住该状态，而非描述符存在性本身。

## 4. 机器结论（供 Gate 27 引用，均由上述测试驱动，非硬编码）

```text
guardless_protected_commit_success_entries = 0
kernel_guard_required_for_success = true
released_guard_cannot_commit = true            # SC-01 / KL-09
lock_identity_checked_at_commit = true         # 入口 + pointer 发布前两次
store_identity_checked = true                  # SC-02
writer_epoch_fence_checked = true              # SC-05 / KL-11
pointer_revision_checked = true                # SC-06 / KL-10
read_only_recovery_needs_no_lock = true        # SC-08
feature_gated_commit_entries = 0               # crate 无 [features]
in_memory_commits_relocked = false (out of P35 scope, zero fs I/O)
```

## 5. 回归证据

- `cargo test -p af-audit-runtime`：**649 passed / 0 failed**（P35 起点 608 → 上一检查点 639 → 本步 +10 SC）。
- `cargo clippy -p af-audit-runtime --all-targets --all-features -D warnings`：零警告；`cargo fmt --check`：干净。
- P33 门 `local-durable-prototype-closure` 160/160、P34 门 `local-crash-recovery-fencing` 168/168 维持 EXIT=0（完整验收步重跑）。
-  advisory 声明上限不变：不防同 UID 恶意进程、不证明断电/生产持久性。
