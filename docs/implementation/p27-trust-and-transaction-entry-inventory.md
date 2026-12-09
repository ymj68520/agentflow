# P27 Trust / Repair / Commit 入口清单（P27-TRUST-AND-TRANSACTION-ENTRY-INVENTORY）

> **文档编号**：AF-P27-ENTRY-INVENTORY@1
> **日期**：2026-11-09
> **方法**：仅依据 `crates/af-audit-runtime/src/` 源码逐符号审计；无源码依据的入口一律不标已验证。
> **纪律**：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN。

## 0. 审计结论摘要（四个 P0 旁路的源码事实）

| 旁路 | 源码事实 | P27 处置 |
|---|---|---|
| Snapshot 自证 | `AuthoritySnapshot::new(rev)` 为 pub，`marker`/`revision` 为 pub 字段，`AuthorityObject` 全字段 pub，`GrantAuthorityBinding` 全字段 pub；`CommitAuthorityGuard::check` 只比较调用方自持 snapshot 与自造 binding 的字段相等性 | 引入 TEST_ONLY `TestAuthoritySourceRegistry` + 密封 `VerifiedAuthoritySnapshotHandle`，受保护提交只认 handle（INV-P27-01，TBV-001..012） |
| Repair 身份分叉 | `RepairTransactionCoordinator::commit` 维护私有 `committed` 索引；`execute_repair_authorized → execute_borrowed` 不接受事务身份、不读写该索引，两个成功入口语义不同 | 统一 `RepairTransactionIdentity` + 聚合 `RepairTransactionLedger` + `RepairCommittedFact`，两入口共用同一索引与冲突指纹（INV-P27-02，TBV-013..018） |
| 提交前 Canonical 缺失 | `AuditStream::append` 为 pub 且接受任意 `idempotency_key`；`TestCommitAuthority::commit_in_model` 不做 canonical 校验；非规范记录可先产生 `ModelCommitFact`，witness 门（ECV-019）只是第二道防线 | 新增密封 `VerifiedPreCommitRecord` + `append_protected`/`commit_authorization_record`，受保护类别在 ModelCommitFact 之前强校验（INV-P27-03，TBV-019..023） |
| 事实可互推 | commit/witness/admission 分属不同类型但无统一的"禁止推断"校验表 | 建立七事实平面表与 CB-01..10 反例（INV-P27-04，TBV-024..026） |

## 1. 受保护写入口逐项清单

### E-01 `InMemoryTransactionBackend::run`
- Symbol：`transaction.rs::InMemoryTransactionBackend::run(&mut self, &TestStoreAuthorityRegistry, &AdmissionTransactionRequest)`
- Visibility：pub
- Caller：crate 内测试/da_transaction harness；release dependents 可构造请求但无法伪造 sealed token/permit/expectation
- State Owner：`InMemoryTransactionBackend.working`（单所有者 TransactionStateSet）
- Authority Source：`TestStoreAuthorityRegistry`（store 侧）+ 调用方自持 `&AuthoritySnapshot`（grant 侧，**自证风险**）
- Expected Revision：expectation 内字段（私有，经 `for_context` 绑定 registry 当前 revision）
- Commit Boundary：clone-and-swap 单一 `self.working = candidate`
- State Mutation：store CAS / ledger consume / proof set / committed map / intent map / generation
- Recovery Source：`recovery_view`（模型内）；`volatile_loss_view` 诚实返回 VOLATILE_STATE_LOST
- Release Reachability：可达，但 freshness/permit/token 均为密封类型
- Bypass Assessment：**P27-01 未闭合** — 调用方可构造 snapshot+binding 自匹配；P26 的 ECV 检查无法识别来源
- Negative Test：AS-01..AS-12（P27 新增）

### E-02 `CommitAuthorityGuard::check`
- Symbol：`freshness.rs::CommitAuthorityGuard::check(registry, store, expectation, fence, &AuthoritySnapshot)`
- Visibility：pub（无状态关联函数）
- Authority Source：入参 snapshot 引用，**无来源校验**
- Commit Boundary：纯校验，无突变
- Bypass Assessment：snapshot.revision 与 binding.snapshot_revision 相等即过第一关；自造 Active 对象可过对象检查
- Negative Test：AS-01/02/03/09

### E-03 `RepairTransactionCoordinator::commit`
- Symbol：`repair_transaction.rs`
- Visibility：pub
- State Owner：coordinator 自持 stream + proof_registry + `committed: BTreeMap<String, CommittedRepair>`
- Authority Source：`RepairAuthorityProof`（密封，issuer 经 resolver）+ `&AuthoritySnapshot`（自证风险同上）
- Commit Boundary：candidate_stream/candidate_ledger 两个顺序赋值（**双写回**，§7.4 panic 窗口）+ committed.insert
- Recovery Source：`recovery_view` 查 committed 索引
- Bypass Assessment：索引只对此入口有效；与 E-04 不共享
- Negative Test：RI-01/05/07/08

### E-04 `execute_repair_authorized` → `RepairTransactionCoordinator::execute_borrowed`
- Symbol：`repair_authority.rs` 薄包装；核心 `pub(crate)`
- Visibility：包装 pub；核心 crate 内
- State Owner：调用方传入的 `&mut AuditStream` + `&mut RepairProofUseRegistry`（**外部所有者，R-B 形态**）
- Authority Source：同 E-03
- Commit Boundary：`*stream = candidate; *proof_registry = candidate;` 两个独立赋值，**无 committed 索引、无事务身份参数**
- Bypass Assessment：**P27-02 未闭合** — 无幂等索引、无冲突指纹、重投递语义与 E-03 不同；`RepairTransactionIdentity::new` 是 pub 任意字符串且本路径不使用
- Negative Test：RI-02/03/04/09/13/16

### E-05 `RepairProofUseRegistry::record_use`
- Symbol：`repair_authority.rs`
- Visibility：**pub**
- State Mutation：used map（proof_id → operation_id）
- Bypass Assessment：单用途校验有效（跨操作 SAV-011），但可被直接调用来制造"已消费"事实而无对应 append；与 E-03/E-04 的组合面需受控
- Negative Test：RI-05/06（消费/追加不对称检测）

### E-06 `AuditStream::append`
- Symbol：`stream.rs`
- Visibility：**pub**
- State Mutation：records/idempotency/idempotency_material
- 现有校验：敏感词、evidence 非空、head CAS、幂等指纹
- Bypass Assessment：**P27-03 未闭合** — 任意调用方可 append `record_type="AUDIT_BACKFILL"` 的记录，外观等同授权 repair；canonical key 无任何强制
- Negative Test：CB-01..03、direct-append runtime 负例

### E-07 `TestCommitAuthority::commit_in_model`
- Symbol：`witness.rs`
- Visibility：pub
- 现有校验：staged 标记、stream/seq/identity 一致
- Bypass Assessment：**不校验 canonical**；非规范记录可取得 `AuditCommittedInModel` 的 ModelCommitFact
- Negative Test：CB-03/04

### E-08 `TestCommitAuthority::issue_bound_test_witness`
- 现有校验：`verify_committed_binding` + `parse_bound_v2_key` 严格门（P26 ECV-019）
- Bypass Assessment：第二道防线有效但在 commit fact 之后；P27 保留并要求提交前门独立存在

### E-09 `append_correction_authorized`
- Symbol：`repair.rs`，独立 `CorrectionAuthority`（密封校验 target stream/seq/evidence）
- Bypass Assessment：类别 AUDIT_CORRECTION 与 repair 分离，权威结构不同；P27 不改写，纳入受保护类别登记

### E-10 遗留 shim：`execute_repair` / `append_correction`
- 均为永久错误（SAV-010 / CPC-012），无突变；保持只读兼容

### E-11 `AuditRecorder::record_projection` / `pre_action_durable_permitted`
- Symbol：`recorder.rs`，writer 为 `PRIMARY_EVIDENCE_PROJECTION` / `PRE_ACTION_DURABLE`
- Bypass Assessment：普通审计投影入口，非 repair 类别；P27 类别门不得误伤（§7.2 区分 General vs Repair-specific）

### E-12 `RepairAuthorityIssuer::issue_proof_resolved`
- 密封 proof 唯一签发路径；自证 `issue_proof` 永久拒绝（AEV-008）
- 残留：其 snapshot 入参同样无来源 registry 背书，P27 增加 handle 重载

## 2. 冻结面与不可改入口

Canonical Journal / Reducer / P3 / Analysis8 / portable golden / 14 HashV1 domains / 22-11-13-5 词汇 / ABI 775 / P17 patch / P18–P26 oracle 与投影：本阶段零修改。所有新增符号限定 `af-audit-runtime` 内部模型与 TEST_ONLY 权威。

## 3. UNVERIFIED 项

无。全部受保护写入口均有源码归属；生产 Durable Backend、跨进程 Authority Store、KMS/Anchor 不存在构造路径，维持 BLOCKED 而非"待验证入口"。
