# P35 Release Probe 语义覆盖清点（Semantic Coverage Inventory）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-FINAL-CONTINUATION@1 §2。
> 机器产物：`docs/implementation/evidence/p35-logs/release-probe-semantic-coverage.json`
> 生成器：`tools/release-probe/semantic-coverage.py`（仅标准库，`python3 -I` 运行）。

## 1. 方法与机器口径

132 个 release 负例已经通过 `verify-independent.py` 的**独立编译**验证（132/132
INDEPENDENTLY_VERIFIED，0 环境错误，诊断全部落在探针自身 span）。本清点回答第二个问题：
**每个探针实际证明了什么安全属性？**

每条映射记录 §2.1 要求的九个字段：

`probe_id / original_target / current_target / expected_security_property /
actual_rust_diagnostic / diagnostic_span / relevant_runtime_entry /
runtime_guard_test / coverage_status`（外加 13 个修复探针的 `repair_note`）。

机器词汇只有三种 `coverage_status`：

| 状态 | 含义 | 可否单独作为运行时安全证明 |
|---|---|---|
| `PRIVATE_BOUNDARY_COMPILE_VERIFIED` | 探针访问真实私有字段/模块/构造器，编译拒绝就是该私有性边界的完整证明 | 否（仅证明私有性） |
| `ENCAPSULATION_PRIVATE_HELPER` | 目标是无私有外部入口的内部 helper，封装即完整边界，附端到端间接证据 | 否（结构上不存在外部运行时入口） |
| `PUBLIC_API_RUNTIME_GUARD_VERIFIED` | 原目标是公共 API；编译探针只证明重定位后的私有边界，运行时安全性必须由列出的真实 `#[test]` 承担 | **是，且仅当 runtime_guard_test 非空且在磁盘上存在** |

### 1.1 被机器拒绝的推断

```text
COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE   # 拒绝
```

生成器对每行强制：`PUBLIC_API_RUNTIME_GUARD_VERIFIED` 必须携带 ≥1 个
`tests/*.rs` 中真实存在的测试函数（启动时全量扫描 `fn name(` 建索引，缺失即
SystemExit(1)）。自校验（`--self-check`，日志 `11-semantic-self-check.log`）
注入三类篡改并全部判 FAIL：

1. 引用不存在的运行时测试 → FAIL；
2. 给探针打上 RUNTIME 状态但零运行时证据 → FAIL；
3. 独立验证报告中任一探针不是 INDEPENDENTLY_VERIFIED → FAIL。

## 2. 汇总（取自机器报告）

```text
total_probes = 144（132 历史 + 12 P35）
PRIVATE_BOUNDARY_COMPILE_VERIFIED = 135
PUBLIC_API_RUNTIME_GUARD_VERIFIED = 8      # 34/52/54/55/58/59/72/108
ENCAPSULATION_PRIVATE_HELPER      = 1      # 56
repaired_weak_probes = 19/20/22/29/34/52/54/55/56/58/59/72/108
p35_probes = 133..144
```

### 2.1 P35 新增探针 133..144（全部 PRIVATE_BOUNDARY_COMPILE_VERIFIED）

| Probe | 私有边界 | 诊断 |
|---|---|---|
| 133 | `LocalKernelWriterGuard.file` 私有字段读 | E0616 |
| 134 | `VerifiedLocalLockIdentity` 私有字段字面量 | E0451 |
| 135 | `WriterLockRecord` 私有字段字面量（epoch 伪造） | E0451 |
| 136 | `LocalFileTransactionStorePrototype.generation` 私有字段写 | E0616 |
| 137 | `CrashExperimentRunIdentity` 私有字段字面量（接管证据伪造） | E0451 |
| 138 | 私有 `commit_locked` 提交核心 | E0425 |
| 139 | crate-private `LocalDurableSnapshotV0` 类型 | E0423 |
| 140 | guard `released` 字段写（生命周期旁路） | E0616 |
| 141 | 私有 `open_lock_file` 关联函数 | E0624 |
| 142 | crate-private `LocalDurableSnapshotV0::encode`（ACK 事实铸造） | E0603 |
| 143 | 私有 `sync_dir` fsync 边界（兼容性 shim 不可旁路） | E0603 |
| 144 | 私有 `POINTER_NAME` 常量（pointer 机制不可外部命名） | E0603 |

133/136 最初因 `loop {}` never-type 字段产生无码诊断（UNCATED_PRIVATE 回退），
已改写为带稳定错误码的私有字段访问；MSRV 声明本身由 Gate S-06/S-07 作为
源码/门禁合同执法，不假装成类型边界。

## 3. 十三个 P35 修复探针的语义审计（§2.2）

### 3.1 四个注释空壳（19/20/22/29）——私有构造限制的真实表达式

修复前只有注释、没有访问表达式，整 crate 编译失败会掩盖其零诊断事实。修复后均为
真实私有字段访问并独立产生 E0616，证明的是**对应内部集合的私有性边界**；
其公共方法的运行时执法由补充引用的测试承担：

| Probe | current_target（诊断） | 运行时补充证据 |
|---|---|---|
| 19 | `ActionTransitionStore.tracks` 写（E0616） | `action_machine::permit_bound_to_another_action_is_rejected`、`full_lifecycle_starts_exactly_once_per_logical_action` |
| 20 | `ConsumptionLedger.entries` 写（E0616） | `operation_consumption::ob01_operation_id_mismatch_is_rejected`、`ob06_one_permit_cannot_back_two_append_identities` |
| 22 | `TestStoreAuthorityRegistry.bindings` 写（E0616） | `store_enforcement::unregistered_store_cannot_mint_an_ownership_token`、`unbound_store_rejects_every_cas_mutation` |
| 29 | `InMemoryTransactionBackend.working` 读（E0616） | `da_transaction::failed_commit_leaves_no_partial_state`、`cas_conflict_has_a_single_winner` |

### 3.2 九个原目标为公共 API 的探针（34/52/54/55/56/58/59/72/108）

编译探针保留为**重定位后私有边界**的证据，绝不计作原公共 API 的运行时安全证明；
运行时证明逐条绑定到真实测试（机器校验存在性）：

| Probe | 编译探针现证明（诊断） | 原公共 API 的运行时守卫证据 |
|---|---|---|
| 34 | `RepairTransactionLedger.proof_index` 私有读（E0616） | `repair_identity::same_identity_with_different_material_conflicts`、`same_proof_under_another_transaction_identity_is_rejected` |
| 52 | `ProtectedOperationBinding` 私有字段结构体字面量（E0451） | `precommit_binding::incomplete_binding_is_rejected`、`post_commit_rebinding_to_another_action_is_rejected`、`canonical_precommit::noncanonical_identity_is_rejected_before_any_fact` |
| 54 | `TestCommitAuthority.working` 私有读（E0616） | `commit_witness::b19_wrong_stream_rejected`、`b25_wrong_authority_revision_rejected` |
| 55 | `AuditCommitWitness` 无私有构造字面量（E0451） | `commit_witness::b26_caller_self_made_witness_impossible`（运行时 PBV-009 拒绝）、`b27_test_witness_fails_production_gate` |
| 56 | `stream::record_digest` 模块私有 fn（E0603） | **ENCAPSULATION**：结构上无外部入口；间接证据 `integrity_chain::record_field_mutation_is_detected_on_corrupted_copy`、`previous_digest_tampering_is_detected_on_corrupted_copy` |
| 58 | `durable::snapshot::StoredRecord` 私有模块项（E0603） | `local_durable_prototype::dl04_corrupt_snapshot_fails_closed`、`dl06_foreign_store_identity_rejected` |
| 59 | `ProtectedAppendPermit::for_repair` pub(crate)（E0624） | `protected_permit::permit_category_mismatch_is_rejected_at_consumption`、`general_append_still_rejects_protected_categories`、`repair_issuer_provenance::self_supplied_context_can_no_longer_mint_a_proof` |
| 72 | `durable::recovery::recover_from_bytes` pub(crate)（E0624） | 公共 `open()` 路径：`dl05_corrupt_pointer_fails_closed`、`dl04_corrupt_snapshot_fails_closed`；另见 P35 `sc07`/`sc08` |
| 108 | `AuditCommitWitness.provenance` 私有读（E0616） | `commit_witness::b18_witness_binds_a_real_model_record`、`b26_caller_self_made_witness_impossible` |

抽查留痕：`b26` 运行时对独立 authority 验证自造 witness 返回 `PBV-009`；
`dl05` 对损坏 pointer 返回 `LocalRecoveryVerdict::Corrupted(RecoveryPointerCorrupt)`。

## 4. 验收结论（§2.3）

- `144 independent compile diagnostics verified`——由 `verify-independent.py` 报告，0 环境错误、全部 own-span；`verify.sh` 整 crate 路径同步 PASS。
- `144 semantic coverage mappings reviewed`——本清点 JSON 144 行，九字段齐全，生成器零退出。
- 8 个公共 API 语义全部有磁盘存在的运行时守卫测试；1 个封装型 helper 明确标注无外部入口。
- 不存在 `COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE` 的可表达路径：
  该状态在机器上只能随运行时证据一起出现，且自校验证明篡改会失败关闭。
- 本清单不改变任何编译探针本身，不放宽白名单，不删除测试。
