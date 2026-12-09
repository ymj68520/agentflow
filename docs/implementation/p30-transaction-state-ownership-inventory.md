# P30 Transaction State Ownership Inventory（P30-TRANSACTION-STATE-OWNERSHIP-INVENTORY@1）

> 日期：2026-11-09
> 范围：`crates/af-audit-runtime/src/` 受保护消费、追加、提交事实与恢复相关入口
> 纪律：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE；RELEASE_BLOCKED；零 commit/push/merge。
> 处置口径：未经可执行反例取证的缺口一律标 `SUSPECTED`，反例落地后在 §3/§4/§5 章节升级为 `CONFIRMED` 并登记 test_reference；已满足的条目标 `VERIFIED` 或 `REFERENCE_PATTERN`。

## 1. 审计方法

- 直接阅读 §2 指定的 15 个源文件，沿调用边记录状态所有者、读集、写集与提交边界；
- 区分「safe Rust 当下不会失败的写入」与「架构上没有受控提交边界」两件事：`BTreeMap::insert` 不返回 `Result` 不等于存在模型事务，故障注入点缺失本身即合同缺口；
- 不新增第二套状态机：所有闭合方案必须复用 `PermitConsumptionLedger`、`AuditStream`、`TestCommitAuthority`、`TestAuthoritySourceRegistry`、`InMemoryTransactionBackend` 的既有状态。

## 2. 入口清单（14 字段）

| entry_id | symbol | visibility | caller | state_owner | authority_source | read_set | write_set | commit_boundary | failure_window | recovery_source | release_reachability | test_reference | disposition |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| TSO-01 | `PermitConsumptionLedger::consume_and_append` | pub | recorder、correction、外部测试 | ledger(self)+外部 `AuditStream` 双所有者 | `ProtectedOperationContext`（test 活解析 / authority crate 内构造） | permit_index、consumed、stream.head | 先 `stream.append_protected`（consumption.rs:520），后 generation/permit_index/consumed（529-543） | 两次独立 `&mut` 写入，无候选、无 swap | append 成功后、索引写入前（当前 infallible，故障不可表达） | `ack_lost_view`/`recovery_view` | 可达 | operation_consumption、rebind_matrix | SUSPECTED→P0-1 |
| TSO-02 | `AuditStream::append_protected` | pub(crate) | 仅 TSO-01 与 repair 聚合 | `AuditStream` | 调用方传入 permit | head、permit 绑定 | 单条 append_inner | 流内单方法 | head CAS（PCV-020/TBV-018） | stream records | 不可达（probe E0624 #50 组） | protected_permit | VERIFIED（机械守卫保持） |
| TSO-03 | `AuditRecorder::pre_action_durable_permitted` | pub | 外部 action 门 | recorder 字段（含内置 ledger）+外部 stream | admission permit→for_pre_action | ledger、stream、action_count、durable_witness | consume_and_append→durable_witness.push→action_count+=1 | 多字段顺序写，无聚合 swap | `CrashPoint` 枚举仅覆盖 BeforeCommit/AfterCommitBeforeAck 两点 | recorder.permit_ledger 查询 | 可达 | action_gate | SUSPECTED→P0-1（pre-action 子项） |
| TSO-04 | `append_correction_authorized`（repair.rs:662） | pub | 外部 correction 调用方 | 外部 ledger 第 5 参+外部 stream 双 `&mut` | for_correction issuer | 同 TSO-01 | 同 TSO-01 | 两参数同为 `&mut` 不构成原子合同 | 同 TSO-01 | 外部 ledger 自查 | 可达 | repair_identity、repair_retention | SUSPECTED→P0-1（correction 子项） |
| TSO-05 | `RepairTransactionLedger::commit`（repair_transaction.rs:310） | pub | `RepairTransactionService` | 单聚合（stream+proof 索引+committed+proof_index） | `source.resolve_current(handle)` 活解析 | 全聚合 clone | 候选上全部写入后 `*self = candidate` 单次发布（456） | **单聚合 clone-and-swap** | swap 前任意 Err 零突变；swap 后无 fallible 调用 | `recovery_view(identity)` 八态视图 | 可达 | repair_transaction 全量 | REFERENCE_PATTERN（P30 协调器范本，不回归） |
| TSO-06 | `PermitConsumptionLedger::verify`（纯函数） | pub | TSO-05 聚合 | 无 | 同 TSO-01 | permit/request/context/stream | 无 | 不适用 | 不适用 | 不适用 | 可达 | repair_transaction | VERIFIED |
| TSO-07 | `TestCommitAuthority::commit_authorization_record`（witness.rs:363） | pub | af-spec fixtures、runtime 测试 | self 内三结构：`facts`/`fact_domains`/`protected_index` | target+domain+**调用方裸 `current_revision: u64`** | staged、stream 记录、protected_index | insert_commit_fact（426）→fact_domains.insert（429）→protected_index.insert（431） | 三结构顺序写，无候选、无 swap | fact 已入、domain/index 未入（当前 infallible，损坏不可模拟）；revision 不可信 | protected_index 私有无公开恢复面 | 可达 | commit_freshness、full_binding_commit、commit_witness | SUSPECTED→P0-2+P0-3 |
| TSO-08 | `TestCommitAuthority::issue_test_witness` | pub | 外部 witness 领用 | self | 无权威读取 | 仅 `facts` | witness 对象 | 不适用 | 不适用 | 不适用 | 可达 | commit_witness | SUSPECTED→P0-2（不校验 fact_domains，CF-11 守卫缺口） |
| TSO-09 | `VerifiedCommitTarget::revalidate`（commit_binding.rs:168） | pub | TSO-07 | 无 | **调用方传入 `current_authority_revision: u64`** | target 八字段+stream | 无 | 不适用 | 数值相等无来源证明 | 不适用 | 可达 | commit_freshness | SUSPECTED→P0-3 |
| TSO-10 | `TestAuthoritySourceRegistry::resolve_current` | pub | context、repair、D-A、freshness | registry 单所有者 | 自身即权威源 | identity/handle 标记/revision/snapshots | 无 | 不适用 | 不适用 | 不适用 | 可达（只读） | capability_domain 等 | VERIFIED（P0-3 复用点） |
| TSO-11 | `CommitAuthorityGuard::verify_source`（freshness.rs:312） | pub | D-A backend | 无（stateless） | registry+handle 活解析 | 快照、grant 绑定 | 无 | 不适用 | 不适用 | 不适用 | 可达 | execution_security 系列 | REFERENCE_PATTERN（受控当前权威读法） |
| TSO-12 | `InMemoryTransactionBackend::run`（transaction.rs:408） | pub | D-A 事务调用方 | 私有 `TransactionStateSet` 单所有者 | registry+handle+store registry | 整个 working set | 候选变更后单次 swap | **clone-and-swap** | `TransactionFault` 24 点确定性注入 | `recovery_view`/`volatile_loss_view` | 可达 | enforcement/transaction 测试 | REFERENCE_PATTERN（§8 存储合同范本） |
| TSO-13 | `TestCommitAuthority::commit_in_model` | pub | 通用记录提交 | self.facts/generation/staged | 无（通用路径） | staged、stream | facts | 单结构 | staged 缺失 PBV-011 | facts 查询 | 可达 | commitment_* | VERIFIED（受保护类别 P28 起拒绝，键空间不冲突） |
| TSO-14 | `PermitConsumptionLedger::ack_lost_view`/`recovery_view`/`volatile_state_lost` | pub | 恢复调用方 | ledger | 无 | consumed | 无 | 不适用 | 不适用 | 六态 verdict | 可达 | operation_consumption | VERIFIED（§6 lineage 扩展基座） |
| TSO-15 | `local_durable_prototype_admission_review`（durable_prototype.rs） | pub | preflight 门禁 | 无（只读评审） | 无 | 环境只读事实 | 无 | 不适用 | 不适用 | 不适用 | 可达 | p29_matrix、gate-21 | VERIFIED（§9 复核基座） |
| TSO-16 | `ActionIntentOutboxCandidate`（transaction.rs:771） | pub | D-C outbox | self | 无 | enqueued/redeliver | outbox 行 | 单结构 | redeliver 幂等 | outbox 查询 | 可达 | D-C 既有测试 | VERIFIED（不回归） |
| TSO-17 | `AuditRecorder::record_projection` | pub | 通用投影 | recorder+stream | 无 | evidence_refs | 普通 append | 单方法 | AUV-005 | stream | 可达 | general_records_remain_unaffected | VERIFIED（通用面不受 P30 影响） |

## 3. 缺口登记（反例取证前状态）

| gap_id | 关联入口 | 不变量 | 假设（待反例证明） | 反例计划 | 取证后状态 |
|---|---|---|---|---|---|
| GAP-P30-1 | TSO-01/03/04 | INV-P30-01 | 消费索引与 stream 追加之间无受控单提交边界，故障阶段无法表达 AT-03/AT-08 类半事务 | AT-01..12 + 候选协调器 `ProtectedAppendTransactionCoordinator` | 待 §3 |
| GAP-P30-2 | TSO-07 | INV-P30-02 | fact/domain/index 三写无共同发布点，损坏态（CF-02/03/05/11/12）无检测 | CF-01..12 + `ProtectedCommitFactState` 聚合 | 待 §4 |
| GAP-P30-3 | TSO-08 | INV-P30-02 | protected witness 签发不校验 domain 旁表，fact 在 domain 缺失时仍可发证 | CF-11 witness 守卫反例 | 待 §4 |
| GAP-P30-4 | TSO-07/09 | INV-P30-03 | `current_revision: u64` 由调用方自报，registry 推进后 expected==自报 current 仍通过（AR-01） | AR-01..10 + 密封 `CurrentAuthorityRevision` 凭证 | 待 §5 |
| GAP-P30-5 | TSO-07/14 | INV-P30-04 | commit authority 无私有恢复查询面，ACK 丢失后无法按事务身份定位 commit fact/domain/index | `RecoveryLineageView` 八态 | 待 §6 |
| GAP-P30-6 | 全局 | INV-P30-05/06 | 未来持久化无统一合同；in-memory 成功缺明确非 durable 标记，存在被误读风险 | `TransactionStateStore` 合同 + 能力矩阵 + 不支持能力枚举 | 待 §8 |

## 4. 审计结论

1. P29 的 PCV 守卫在**判别层**完整（所有非法输入在写入前被拒），当前 safe Rust 路径上没有可自然触发的半事务；缺口位于**提交结构层**：两个写入平面（ledger/stream、fact/domain/index）缺少单一受控发布边界，且故障模型无法在阶段间注入。
2. Repair（TSO-05）与 D-A（TSO-12）已实现 clone-and-swap 单聚合，是 P30 闭合必须复用的两种现成范本，不需要发明新机制。
3. P0-3 是实质语义缺口：commit 路径的「当前修订」是裸 `u64`，与 P27 已建立的 registry 活解析（TSO-10/11）没有接线。
4. 全部闭合均为内部 API 收紧与新增内部类型，不触碰冻结面；外部可达面只减不增。

---

## P30 闭包记录（2026-11-10 执行后）

全部六个缺口已通过候选-交换（candidate-swap）单一发布边界闭合；历史 PCV/TBV 词汇保留，新增 TIV 族承载结构违规。

| 缺口 | 闭合机制 | 拒绝诊断 | 可执行测试 | 状态 |
|---|---|---|---|---|
| GAP-P30-1 | `ProtectedAppendTransactionCoordinator` + `publish_protected_append` 候选交换；`consume_and_append` 委托统一驱动 | TIV-003/004/005/007 | `protected_transaction`（12 外部 + 6 单元） | CONFIRMED CLOSED |
| GAP-P30-2 | `CommitAuthorityWorkingSet` 统一 facts/domains/indexes/tx-index，候选验证后单次 swap | TIV-009..015 | `commit_aggregate`（7）+ `witness::p30_aggregate_tests`（5） | CONFIRMED CLOSED |
| GAP-P30-3 | `issue_protected_test_witness` 强制 domain 在场；缺失即 TIV-013 | TIV-013 | `commit_aggregate::cf08*`、`cf02_cf11*` | CONFIRMED CLOSED |
| GAP-P30-4 | `CurrentAuthorityRevision` 密封凭证，仅 `resolve_current_revision` 活解析可铸造；裸 u64 退出 commit 签名 | TIV-016..021、PCV-021..023 | `authority_revision`（9） | CONFIRMED CLOSED |
| GAP-P30-5 | `commit_recovery_view` + `transaction_index` + `RecoveryLineageView` 八态谱系 | TIV-023..028 | `recovery_lineage`（6）、`commit_aggregate` 恢复用例 | CONFIRMED CLOSED |
| GAP-P30-6 | `TransactionStateStore` 合同 + 纯内存参考实现 + 四类耐久性声称全拒 | TIV-029..033 | `storage_contract`（7）、`release_p30_surface`（3） | CONFIRMED CLOSED |

### 处置更新

- **TSO-01..TSO-04（消费/追加平面）**：唯一算法为 `publish_protected_append`；公开协调器与遗留 ledger 入口共享同一发布边界，`commit_boundary` 均为 *single model state publication*。
- **TSO-07..TSO-09（提交平面）**：`commit_authorization_record` 现在以 registry+handle 在提交点活解析当前修订，并在 `CommitAuthorityWorkingSet` 候选上一次性发布 fact/domain/index/tx-index。
- **TSO-17（无第二状态机）**：`InMemoryTransactionStateStore` 仅持有 CAS/fence 提交记录，不含工作流/命令/opcode；能力矩阵中三个真实后端类保持未实现。
