# P35 Takeover / ACK / Recovery 逐案证据（Per-case Evidence Provenance）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-FINAL-CONTINUATION@1 §3。
> 机器证据：`docs/implementation/evidence/p35-logs/takeover/tk01..tk12.json`
> 运行日志：`13-tk-gated.log`（真实终止）、`14-tk-generic.log`（NOT_RUN 合同）。
> 测试源：`crates/af-audit-runtime/tests/p35_takeover_recovery.rs`。

## 1. 复用而非重建

P35 不创建第二套 Recovery 状态机。12 个案例全部复用 P34 既有组件：

- `LocalCrashExperimentSupervisor`（只终止自己 spawn 的自有子进程，wait 回收，PID 复用审计不变）；
- 15 个 `CrashPhase` 确定性屏障与 `PHASE_REACHED/RELEASE/RESULT` 行协议；
- `spawn_recovery` 独立恢复子进程（无共享内存）；
- `classify_crash_recovery` / `commit_ack_case_expectation` 既有分类器；
- `crash_safe_cleanup` 所有权验证清理。

P35 新增的只有内核 flock 层：写者子进程在 record guard 之后持有
`LocalKernelWriterGuard`（`child.rs`），进程死亡时内核自动释放 flock。

## 2. 18 字段合同（每条 JSON 记录，机器校验长度）

`case_id, run_id, supervisor_identity, child_identity, phase_barrier,
lock_acquired_before, termination_observed, writer_epoch_before,
writer_epoch_after, pointer_revision_before, pointer_revision_after,
recovered_transaction_identity, expected_verdict, actual_verdict,
evidence_level, kernel_lock_token, store_identity, sandbox_root`

`expected_verdict` 与 `actual_verdict` 逐案相等；证据级别词汇：

| evidence_level | 含义 | 案例 |
|---|---|---|
| RUNTIME_IN_PROCESS | 真实 guard/store 操作，进程内 | tk01, tk08, tk09, tk10, tk11, tk12 |
| RUNTIME_PROCESS | 真实独立进程（p35-lock-child）flock 观察 | tk02, tk03 |
| RUNTIME_FAULT_INJECTION | 确定性故障点（AckLoss），无终止 | tk07 |
| RUNTIME_TERMINATION | 自有子进程受控 SIGKILL（signal=9 实测） | tk04, tk05, tk06 |
| NOT_RUN_ADMISSION_ONLY | 未设实验门时的准入合同，禁止伪造结果 | tk04/05/06 的 generic 模式 |

## 3. 十二场景与 §3.1 的对应

| Case | §3.1 场景 | 实测裁定（摘要） |
|---|---|---|
| tk01 | A 持锁完成提交 | revision 0→1，COMMIT_OK |
| tk02 | A 存活期间 B 无法取得独占锁 | 独立进程报 P35_CONTENDED，无提交 |
| tk03 | A 正常释放后 B 获取 | CONTENDED→ACQUIRED，同一锁对象 |
| tk04 | A 在受控屏障被终止，B 恢复后取锁 | BeforePointerRename 终止；恢复 PREPARED_ONLY、无 pointer；所有权清理孤儿后 B 提交 gen-1 |
| tk05 | A 在 pointer 发布之前退出 | 孤儿 generation 被分类器拒绝（LCR-019），不自我晋升；无候选窗口保持 HISTORY_UNKNOWN |
| tk06 | A 在 pointer 发布之后、ACK 之前退出 | 恢复 COMMITTED + SYNC_SEQUENCE_INCOMPLETE；B 重验 revision，stale 候选被 fence，gen-1 不被覆盖 |
| tk07 | sync 完成但客户端 ACK 丢失 | AckLoss 故障 → ACK_LOST_AFTER_LOCAL_COMMIT；恢复 PUBLISHED_ACK_UNKNOWN，仅查询 |
| tk08 | B 取锁后重验 pointer revision | 相等通过、落后候选被 KLV revision mismatch 拒绝 |
| tk09 | B 同身份同材料重投 | 单调 gen 1→2，恢复指向最新 |
| tk10 | B 同身份不同材料重投 | 新 generation、payload 摘要不同；**不做 exactly-once 声称** |
| tk11 | B 拒绝旧 owner epoch | fence=5 vs epoch=1 → DLV-006 / KLV KernelStaleWriterEpoch |
| tk12 | 不能从文件存在推导生产 Witness/Provider Applied | LCR-044/045/046、KLV-045..048 稳定码；provider_unknown_blocked 行保持 ProductionEvidenceBlocked |

## 4. 五条禁止推断（§3.3）的执法位置

```text
KERNEL_LOCK_RELEASED != PREVIOUS_COMMIT_NOT_APPLIED
  -> tk05：flock 释放后分类仍是 HISTORY_UNKNOWN / 孤儿拒绝，不判 NOT_APPLIED
ACK_MISSING != SAFE_TO_RETRY
  -> tk07：reject_missing_ack_as_not_applied(false) = Err(MissingAckInferredNotApplied)
POINTER_PRESENT != POWER_LOSS_DURABLE
  -> tk06：reject_pre_sync_durability_claim = Err；LCR-044/KLV-047 稳定码
AUDIT_RECOVERED != WITNESS_ISSUED
  -> tk12：恢复产物只有 LocalRecoveryVerdict，无 witness/provider token；
     b26（commit_witness）运行时拒绝自造 witness（PBV-009）
PROVIDER_UNKNOWN != NOT_APPLIED
  -> tk12：review_resource_constraints 的 provider_unknown_blocked 行
     标签恒为 ProductionEvidenceBlocked（provider 幂等合同缺失）
```

## 5. 诚实性边界

- 真实终止仅在 `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 下执行；generic 模式下 tk04/05/06
  写 NOT_RUN 记录并实际跑一遍准入检查（`assert_admitted`），不打印任何伪造的 phase/信号。
- SIGKILL 只作用于本测试自己 spawn 的 admitted child；它证明进程生命周期与 flock 自动释放，
  **不证明断电、宿主文件系统崩溃或生产持久性**（LCR-044/KLV-047）。
- P34 历史 27 项终止实验只保留汇总证据，本阶段**不回填**逐案明细；
  本文件 12 条全部来自 P35 新执行的真实运行。
- tk10 明确记录文件 store 层无事务去重：重投即新 generation，exactly-once 属上层协议，
  与 `EXTERNAL_EXACTLY_ONCE = BLOCKED` 一致。
- 所有沙箱位于 `target/p35-local-writer/takeover/<run-id>/`，无 `/tmp` 写入。
