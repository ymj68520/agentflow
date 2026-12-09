# Runtime Machine Closure Register — P10

> **文档编号**：AF-RUNTIME-CLOSURE-P10@1
> **日期**：2026-11-05
> **机器投影**：[`runtime-machine-closure-register.json`](./runtime-machine-closure-register.json)
> （schema `agentflow.internal.runtime-machine-closure-register/1-draft`，
> 由 `spec-check runtime-contracts export` 从嵌入 `af-spec` 的唯一手工数据源渲染；
> 字节级一致性由测试 `committed_json_projection_matches_the_embedded_inventory` 强制）
> **状态**：**NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE**
>
> 本登记表不分配 SpecificationId、RuleId、ABI number 或 digest domain，不写入
> `spec/registry/**` 与 `spec/tables/rule-areas.json`。它只盘点 P1–P9 运行时
> 合同的机器定义成熟度，并由 `af-spec::runtime_validation`（25 个 RCV 检查）
> 与 `af-spec::runtime_readiness`（默认 fail-closed 的发布评估器）机器执行。

## 0. 词汇与证据纪律

### 0.1 normative_status（任务 §3.1，封闭六值）

| token | 含义 |
|---|---|
| `FROZEN_MACHINE_DEFINED` | 字段级机器定义存在于已注册 AFIDL/ABI（本批 0 项） |
| `NORMATIVE_SEMANTICS_ONLY` | 规范散文冻结语义，无字段级机器 schema |
| `INTERNAL_MODEL` | 仅 P4–P9 Rust 内部模型，无 AFIDL、无 wire |
| `REFERENCE_ONLY` | 参考实现制品，明确不是机器权威 |
| `MISSING` | 规范命名但无 Rust 类型、无机器制品 |
| `CONFLICTED` | 规范来源不一致或兼容性冲突显式开放 |

辅助维度（均为封闭枚举，机读值见 JSON）：`field_definition_status`
（FIELD_AFIDL_FROZEN / PARTIAL_MACHINE_FIELDS / INTERNAL_ENCODING_ONLY /
SEMANTIC_DESCRIPTION_ONLY / MISSING）、`identity_definition_status`
（FORMAL_IDENTITY_FROZEN / INTERNAL_NEWTYPE_ONLY / SEMANTIC_DESCRIPTION_ONLY /
MISSING / NOT_APPLICABLE）、`digest_domain_status`（FORMAL_HASH_V1 /
INTERNAL_SHA256_ONLY / NONE / NOT_APPLICABLE）、`golden_status`
（GOLDEN_FROZEN / DRAFT_BLOCKED / INTERNAL_EXPECTATIONS_ONLY / NO_ORACLE）、
`compatibility_status`（FROZEN_COMPATIBLE / INTERNAL_ONLY_NO_WIRE /
CONFLICT_TRACKED / MISSING）。

### 0.2 成熟度（任务 §6.3，辅助状态，不替换任何既有注册表状态）

`SOURCE_VERIFIED → DRAFT_ARTIFACT → MACHINE_REGISTERED → CONFORMANCE_FROZEN
→ RUNTIME_VERIFIED`，以及 fail-closed 的 `RELEASE_BLOCKED`。当前聚合结论：
**RELEASE_BLOCKED**（52 项中 3 项 blocked、2 项 SOURCE_VERIFIED、47 项
DRAFT_ARTIFACT；MACHINE_REGISTERED 及以上为 0）。全工作区测试通过不会改变该
结论——发布门只认真实机器制品、独立 golden 与兼容证据。

### 0.3 证据与冻结纪律

- 每个 `INTERNAL_MODEL`/`REFERENCE_ONLY` 合同必须列出真实代码符号与测试文件；
  校验器在 repo 模式下做词法存在性验证（RCV-013）。
- 内部 plain-SHA-256（P5 `internal_sha2` 谱系）一律记 `INTERNAL_SHA256_ONLY`，
  即使对应 HashV1 domain 已在 14-domain 注册表登记；登记但未消费的 domain
  在 `formal_digest_domain` 显式保留，禁止冒充正式 canonical digest（RCV-010）。
- 任何字段缺口必须在 `blocking_reason` 显式承认（RCV-006）；冲突必须链接
  `KNOWN_CONFLICTS`（RCV-015）。
- 13/22/11/5 封闭词汇由 `VOCABULARY_BINDINGS` 与 `af-spec::opcodes` 常量做
  逐元素相等 drift 检查（RCV-008），不允许静默增减。

## 1. M1 — Run Baseline / Plan（9 项）

| contract_id | 对象 | status | schema / field | digest | golden | 代码与测试证据 | 阻断与下一步 |
|---|---|---|---|---|---|---|---|
| M1-WORKFLOW-VERSION | WorkflowVersion / DeploymentRevision / Deployment | MISSING | 散文字段（v6 §24.3） | N/A | NO_ORACLE | 无类型 | AFIDL 编号授权后物化版本/部署 AFIDL |
| M1-PLAN-CORE | PlanCore + PlanCoreDigest | NORMATIVE_SEMANTICS_ONLY | NON_NORMATIVE_DRAFT draft@1，内部编码 | **FORMAL_HASH_V1**（domain `plan-core`；payload 为实现 DRAFT） | 内部期望 | `af_compiler::PlanCore`；compiler_pipeline / static_surface | wire AFIDL 缺失；`publishable()` 三 blocker 未清；需 AFIDL 编号 |
| M1-PLAN-LOCKGRAPH | LockGraph + LockGraphDigest | NORMATIVE_SEMANTICS_ONLY | 内部编码 draft@1 | **FORMAL_HASH_V1**（domain `lock-graph`） | 内部期望 | `af_compiler::LockGraph`；compiler_pipeline | payload tag 为实现 DRAFT；随 PlanCore 一起冻结 |
| M1-RUN-MANIFEST | RunManifest（v6 §24.4 八字段根对象） | MISSING | 散文字段 | domain `run-manifest` 已登记、无物化 | NO_ORACLE | 无类型 | 需 AFIDL + 在已登记 domain 上物化 digest |
| M1-EPOCH-MANIFEST | ExecutionEpochManifest / ExecutionEpoch | INTERNAL_MODEL | 内部 newtype（u64） | N/A | 内部期望 | `af_durability::ExecutionEpoch`；fencing.rs | epoch manifest 与 MigrationApplied 激活 schema 缺失 |
| M1-SEMANTICS-PROFILE | RuntimeSemanticsProfile | REFERENCE_ONLY | 内部 ReferenceProfile | N/A | 内部期望 | `af_reference_interpreter::ReferenceProfile` | 参考适配器，非机器 profile；随 RunManifest 冻结 |
| M1-BINDING-SNAPSHOT | Pinned BindingSnapshot | INTERNAL_MODEL | 内部 PlanPin 三元组 | INTERNAL_SHA256_ONLY | 内部期望 | `af_durability::PlanPin`；checkpoint_recovery | v6 §24.3 封闭可达闭包与排除清单未机器化 |
| M1-RUN-ADMISSION | Run admission / RunStarted seq=1 | INTERNAL_MODEL | 内部 gate/store 行为 | N/A | 内部期望 | `DurabilityStore`/`AcceptanceGate`；journal_gate / fencing | CanonicalStartRunRequest、StartRunIdempotencyKey、StartRequestDigest 缺失 |
| M1-PUBLISH-GATE | PlanCore::publishable() 三 blocker | INTERNAL_MODEL | 内部枚举 | N/A | NO_ORACLE | `af_compiler::PublishBlocker`；static_surface + 本 crate runtime_contracts | 三 blocker 原样保持；P10 不得开门（RCV-023 词法守卫） |

## 2. M2 — Canonical Journal（10 项）

| contract_id | 对象 | status | schema / field | digest | golden | 代码与测试证据 | 阻断与下一步 |
|---|---|---|---|---|---|---|---|
| M2-JOURNAL-ENVELOPE | JournalEventEnvelope（v6 §22.5 **15 字段**；P11 §6 审计纠正 P10“14 字段”文档缺陷） | INTERNAL_MODEL | NON_NORMATIVE_DRAFT draft@1，内部结构与 v6 15 字段一一对应 | INTERNAL_SHA256_ONLY；domain `journal-event-payload` 登记未用 | 内部期望 | `af_durability::JournalEventEnvelope`；journal_gate / crash_matrix | envelope AFIDL + field_no 缺失；需迁移到 HashV1 |
| M2-EVENT-ID | JournalEventId | INTERNAL_MODEL | `event_id: String`，无独立类型 | N/A | 内部期望 | JournalEventEnvelope；journal_gate | 派生算法与 wire 形式未冻结 |
| M2-EVENT-KEY | JournalEventKey | INTERNAL_MODEL | `event_key: String` + DedupeInput | INTERNAL_SHA256_ONLY | 内部期望 | `DedupeInput`/`KeyBinding`；journal_gate / signal_await | 各服务前缀词汇非冻结派生 |
| M2-JOURNAL-SEQ | JournalSeq（per-Run 连续序） | INTERNAL_MODEL | `journal_seq: u64` | N/A | 内部期望 | `JournalState`；crash_matrix | 无 global seq 的 wire 表达未冻结 |
| M2-RUN-STARTED | RunStarted 固定 seq 1 | INTERNAL_MODEL | 内部规则 | N/A | 内部期望 | JournalState；journal_gate / fencing | 无独立 golden journal 字节向量 |
| M2-EVENT-PAYLOADS | 22 类事件 payload | INTERNAL_MODEL | 部分机器字段；内部 `EventPayload` 枚举 | INTERNAL_SHA256_ONLY；domain 登记未用 | **DRAFT_BLOCKED**（TODO-ARTIFACT-003） | `af_reference_interpreter::EventPayload`；crash_matrix / recovery_consistency / opcode_sheets | 22 名称封闭冻结，payload AFIDL 缺失；unknown variant fail-closed 有证据 |
| M2-CANDIDATE | ExternalSemanticCandidate / PendingFact | INTERNAL_MODEL | 内部结构 | INTERNAL_SHA256_ONLY | 内部期望 | `ExternalSemanticCandidate`/`PendingFactStore`；journal_gate / dispatcher_ingress | 跨区域 durable ingress wire 缺失（P9 单进程） |
| M2-ACCEPTANCE-GATE | Canonical Acceptance Gate（head−processed∈{0,1}） | INTERNAL_MODEL | 内部谓词 | N/A | 内部期望 | `AcceptanceGate`；journal_gate | v6 §24.18 已取消 CanonicalAcceptanceLease，禁止再引入 |
| M2-DEDUPE | EventKey dedupe/conflict digest | INTERNAL_MODEL | 内部 (type, DedupeInput) 散列 | INTERNAL_SHA256_ONLY | 内部期望 | `DedupeInput`；journal_gate | 无 frozen oracle 字节；同 key 异 payload conflict 已 fail-closed |
| M2-EVENT-NAMING-MAP | v6 §24.5 散文名 vs 冻结 22 名 | **CONFLICTED**（NAMING-1，MAPPED） | 部分机器字段 | N/A | DRAFT_BLOCKED | `af_spec::opcodes::JOURNAL_EVENT_FAMILY`；opcode_sheets | 仅映射不新增事件；待规范原文授权后对齐散文 |

命名映射要点（NAMING-1）：散文 `PauseRequested/ResumeRequested/CancelRequested` →
机器 `RunPauseRequested/RunResumeRequested/RunCancelRequested`；
`InvocationPreparationResolved` → `InvocationPreparationOutcome`；
`ChildExecutionStarted/ChildExecutionTerminal` → `ChildStarted/ChildTerminal`；
决策概念 `ComputationRetryDecision` → 事件名 `RetryDecision`（DECISION_EVENT_MAP
已在 P2 冻结确认）。

## 3. M3 — SemanticExecutionState（12 项）

| contract_id | 对象 | status | schema / field | digest | golden | 代码与测试证据 | 阻断与下一步 |
|---|---|---|---|---|---|---|---|
| M3-SEMANTIC-STATE | SemanticExecutionState = materialize(Plan,Baseline,J) | REFERENCE_ONLY | 内部 draft@0 状态 | NONE；domain `semantic-execution-state` 登记未用 | 内部期望 | `ReferenceSemanticState`；reference_semantics / cross_validation | 状态 AFIDL 缺失；参考实现永非机器权威 |
| M3-INSTANCE-STATE | ComputationInstanceState / 13 InstanceKind | REFERENCE_ONLY | 内部 enum/struct | N/A | 内部期望 | `ComputationInstanceState`；invariant_groups | sheet durable_state_shape 的 blocked 字段待物化 |
| M3-SCOPE-TREE | Scope 树（无环、无 detached child） | REFERENCE_ONLY | 内部 OccurrencePath | N/A | 内部期望 | `OccurrencePath`；invariant_groups | owning_scope_id wire 字段缺失 |
| M3-OCCURRENCE-IDENTITY | ComputationInstanceId | INTERNAL_MODEL | 内部确定性字符串键（RuntimeOccurrence 分类） | N/A | 内部期望 | `ComputationOccurrence`；identity_categories | 派生规则无 wire 表达 |
| M3-LIFECYCLE-LATCH | 生命周期 / forward-outcome latch | REFERENCE_ONLY | 内部 LifecyclePhase | N/A | 内部期望 | `LifecyclePhase`；invariant_groups | terminal 词汇 wire 编码缺失 |
| M3-INVOCATION-ATTEMPT | Invocation/Attempt 状态与 ordinal | INTERNAL_MODEL | 内部阶段枚举 | N/A | 内部期望 | `InvocationState`/`AttemptController`；conformance / replacement_recovery | worker 协议 AFIDL 缺失 |
| M3-WAIT-TIMER-CHILD | Wait/Timer/Child durable state | INTERNAL_MODEL | 内部状态结构 | N/A | 内部期望 | AwaitState/TimeoutState/CallSubflowState；timer_virtual | P7 服务为模拟态，无 durable 后端 |
| M3-MAILBOX | Signal mailbox（单次消费、journal 序） | INTERNAL_MODEL | 内部 MailboxSignal/MailboxView | N/A | 内部期望 | `MailboxSignal`/`MailboxView`；signal_await | 跨 epoch correlation 规则 blocked |
| M3-COMPENSATION-RECOVERY | Compensation / recovery state | INTERNAL_MODEL | 内部 ledger 枚举 | N/A | 内部期望 | CompensationState/EffectReceiptState；compensation_budget | recovery outcome golden 缺失 |
| M3-DECISION-RECORD | Internal Decision Record（封闭五项） | INTERNAL_MODEL | 内部 RecordedDecision | N/A | 内部期望 | `RecordedDecision`；reference_semantics / append_turn | 五概念冻结，record wire 字段缺失；live/replay exact-compare 已实现 |
| M3-STATE-DIGEST | StateDigest | INTERNAL_MODEL | 内部投影文本编码 | INTERNAL_SHA256_ONLY；domain 登记未用 | NO_ORACLE | `SemanticStateProjection`；checkpoint_recovery | 禁止把投影 digest 当正式 StateDigest；需先冻结 canonical state bytes |
| M3-STATE-SCHEMA-VERSION | 状态 schema 版本 | INTERNAL_MODEL | 内部 `/0-draft` 常量 | N/A | 内部期望 | `CheckpointStateSnapshot`；checkpoint_recovery | 未知 version cache-miss、未知 journal variant fail-closed 已区分 |

## 4. M4 — AppendTurn / Command / Outbox（12 项）

| contract_id | 对象 | status | schema / field | digest | golden | 代码与测试证据 | 阻断与下一步 |
|---|---|---|---|---|---|---|---|
| M4-TURN-ID | TurnId | INTERNAL_MODEL | 内部 TurnKey 三元组 | N/A | 内部期望 | `TurnKey`；append_turn | wire identity/label 派生未冻结 |
| M4-TURN-COMMIT-DIGEST | TurnCommitDigest | INTERNAL_MODEL | 五段材料内部散列 | INTERNAL_SHA256_ONLY | 内部期望 | `TurnCommitDigest`；append_turn | 无 HashV1 domain、无 canonical-byte oracle |
| M4-APPEND-TURN | AppendTurn 五元组原子提交 | INTERNAL_MODEL | 内部 clone-and-swap 事务 | INTERNAL_SHA256_ONLY | 内部期望 | TurnProposal/CommittedTurn/`DurabilityStore`；append_turn / crash_matrix | 持久事务字节与 wire turn envelope 缺失（需 durable 后端） |
| M4-PROCESSED-SEQ | processed seq + journal 派生 state pointer | INTERNAL_MODEL | 内部 u64 指针 | N/A | 内部期望 | ReferenceSemanticState；append_turn | 指针字段待入 turn/state AFIDL |
| M4-TURN-DECISIONS | turn 内 internal decision events | INTERNAL_MODEL | 限定冻结五 payload | N/A | 内部期望 | TurnProposal；append_turn | decision journal 字节为内部编码 |
| M4-COMMAND-ENVELOPE | RuntimeCommandEnvelope（v6 §22.6 十字段）/ 11 commands | INTERNAL_MODEL | NON_NORMATIVE_DRAFT draft@1，内部 CommandPayload | INTERNAL_SHA256_ONLY；domain `runtime-command-payload` 登记未用 | DRAFT_BLOCKED | `CommandPayload`；outbox_tests / opcode_sheets | 11 名称封闭冻结；envelope AFIDL 缺失；未知 command fail-closed |
| M4-COMMAND-ID | CommandId（逻辑动作身份） | INTERNAL_MODEL | 内部 `command-id\x1f..` 派生 | INTERNAL_SHA256_ONLY | 内部期望 | `CommandId`；outbox_tests / dispatcher_ingress | 构造不含 region/dispatcher/delivery 已由构造保证；frozen 派生字节缺失 |
| M4-SLOT-KEY | CommandSlotKey | INTERNAL_MODEL | 内部 String | N/A | 内部期望 | `CommandSlotKey`；outbox_tests | slot 分配词汇未冻结 |
| M4-OUTBOX-ENTRY | 事务 Outbox / ACK FSM | INTERNAL_MODEL | 内部状态机 | INTERNAL_SHA256_ONLY | 内部期望 | OutboxEntry/OutboxState；outbox_tests | durable outbox 存储 schema 缺失 |
| M4-DELIVERY | DeliveryId / Delivery（多对一） | INTERNAL_MODEL | 内部 u64 | N/A | 内部期望 | DeliveryId/Delivery；outbox_tests | 物理投递 envelope/wire 缺失 |
| M4-DISPATCH-FENCE | CommandDispatchGeneration / DispatchFence | INTERNAL_MODEL | 内部 newtype | N/A | 内部期望 | `CommandDispatchGeneration`；dispatcher_ingress | 规范 fence wire schema 缺失；P9  fencing 限单进程 |
| M4-HANDLER | Handler durable acceptance / cancel tombstone | INTERNAL_MODEL | 内部 SimulatedHandler | N/A | 内部期望 | SimulatedHandler/HandlerTargetState；outbox_tests / cancellation_outcome | 真实 transport 的 handler 协议缺失 |

## 5. M5 — Recovery / Authority Dependencies（9 项）

| contract_id | 对象 | status | schema / field | digest | golden | 代码与测试证据 | 阻断与下一步 |
|---|---|---|---|---|---|---|---|
| M5-CHECKPOINT | CheckpointStateSnapshot（缓存非权威） | INTERNAL_MODEL | 内部快照 + JournalAnchor | INTERNAL_SHA256_ONLY | 内部期望 | CheckpointStateSnapshot；checkpoint_recovery | v6 §24.19 durable refs/强闭包字段未机器化；unknown version fallback 与 unknown journal fail-closed 已分离 |
| M5-WRITER-FENCE | JournalWriterFence | INTERNAL_MODEL | 内部三字段结构 | N/A | 内部期望 | `JournalWriterFence`；fencing / ownership_fencing | 跨进程 wire fence schema 缺失 |
| M5-OWNER-GENERATION | RunOwnershipRecord / RunOwnerGeneration | INTERNAL_MODEL | 内部 CAS 记录 | INTERNAL_SHA256_ONLY | 内部期望 | RunOwnershipRecord/RunOwnerGeneration；ownership_fencing | 持久 ownership 存储与跨进程线性化缺失 |
| M5-OWNERSHIP-LEASE | RunOwnershipLease | INTERNAL_MODEL | P9 单进程 VirtualTick 模型 | N/A | 内部期望 | `af_coordination_runtime::RunOwnershipLease`；ownership_fencing | **禁止宣称分布式 Lease / RPO=0**；需 distributed-runtime@1 服务化 |
| M5-ATTEMPT-LEASE | AttemptExecutionLease + Started Barrier | INTERNAL_MODEL | 内部 permit/lease | N/A | 内部期望 | AttemptExecutionLease/StartPermit；started_barrier | worker wire protocol AFIDL 缺失 |
| M5-EFFECT-RECEIPT | EffectReceipt / ReceiptLedger | INTERNAL_MODEL | 内部证据模型 | INTERNAL_SHA256_ONLY | 内部期望 | EffectReceipt/ReceiptLedger；receipt_recovery | receipt AFIDL 与跨服务证据链缺失 |
| M5-DISPATCH-RECORD | ProviderDispatchRecord（record-before-call） | INTERNAL_MODEL | 内部 DispatchLog | INTERNAL_SHA256_ONLY | 内部期望 | ProviderDispatchRecord/DispatchLog；adapter_gate | 仅进程内事务模型，非持久保证 |
| M5-OBLIGATION | RuntimeObligation / ObligationStore | INTERNAL_MODEL | 内部义务生命周期 | N/A | 内部期望 | ObligationStore/Obligation；policy_obligation | template AFIDL 本身是 PlanCore 发布 blocker 之一（CONFLICT_TRACKED） |
| M5-RECONCILE-UNKNOWN | Reconciliation / UNKNOWN | INTERNAL_MODEL | 内部恢复决策 | N/A | 内部期望 | RecoveryCapsule/RetryDecision；receipt_recovery / e2e_coordination | recovery outcome golden 与真实 provider 和解缺失 |

## 6. 不变量链（任务 §6.2，6 条，机器校验 RCV-016）

| chain | 陈述 | links | 证据测试 |
|---|---|---|---|
| IC-1 | Journal → Reducer → State → Command | M2-JOURNAL-ENVELOPE, M3-SEMANTIC-STATE, M4-APPEND-TURN, M4-OUTBOX-ENTRY | cross_validation.rs, append_turn.rs |
| IC-2 | Command → Handler → Candidate → Journal | M4-OUTBOX-ENTRY, M4-HANDLER, M2-CANDIDATE, M2-ACCEPTANCE-GATE | outbox_tests.rs, journal_gate.rs |
| IC-3 | Started Fact → StartPermit → effect-capable execution | M2-EVENT-PAYLOADS, M5-ATTEMPT-LEASE, M5-DISPATCH-RECORD | started_barrier.rs |
| IC-4 | Intent → Grant → Dispatch → Receipt | M5-DISPATCH-RECORD, M5-EFFECT-RECEIPT, M5-RECONCILE-UNKNOWN | adapter_gate.rs, e2e_security.rs |
| IC-5 | Owner Generation → Writer Fence → Canonical Commit | M5-OWNER-GENERATION, M5-WRITER-FENCE, M4-APPEND-TURN | fencing.rs, ownership_fencing.rs |
| IC-6 | Checkpoint 是 replay 缓存，永非 canonical authority | M5-CHECKPOINT, M3-SEMANTIC-STATE, M2-JOURNAL-ENVELOPE | checkpoint_recovery.rs |

## 7. 显式冲突登记（RCV-015 强制不可静默）

| conflict | status | 内容 | 关闭授权 |
|---|---|---|---|
| C-4 | **BLOCKED** | OPCODE rule area / AF-OPCODE-* / `agentflow.kernel.opcode-sheets@1` 注册被 Analysis8 staging 快照与 portable-root-export golden 内嵌旧摘要钉死；注册会使 compiler identity 降级 Unregistered | STAGING_REMATERIALIZATION（独立授权阶段，禁止刷新 staging/golden 消除错误） |
| NAMING-1 | MAPPED | v6 §24.5 散文事件名与冻结 22 机器名的映射（见 §2），不新增事件类别 | NORMATIVE_RETRIEVAL（规范原文修订授权） |

## 8. Oracle 缺口矩阵（任务 §8.1，9 类期望制品）

| expected artifact | 主合同 | status | 缺口原因 |
|---|---|---|---|
| Expected ACE1 bytes（runtime wire 对象） | M2-JOURNAL-ENVELOPE | **BLOCKED** | 无 runtime AFIDL；ACE1 golden 仅覆盖冻结静态 schema |
| Expected canonical digests（journal/turn/state） | M3-STATE-DIGEST | **BLOCKED** | 内部 SHA-256 非 HashV1；canonical bytes 未冻结 |
| Expected identities（event/command/turn 派生） | M4-COMMAND-ID | INTERNAL_ONLY | 派生规则在代码中存在，无 frozen expected-id 向量 |
| Expected canonical journal histories | M2-EVENT-PAYLOADS | INTERNAL_ONLY | P5 journal 为进程内夹具；runtime golden 清单保持 draft_blocked |
| Expected internal decisions | M3-DECISION-RECORD | INTERNAL_ONLY | scenario corpus 断言决策语义，无独立 decision golden |
| Expected runtime commands | M4-COMMAND-ENVELOPE | **BLOCKED** | command envelope AFIDL 与 golden 向量双缺 |
| Expected semantic state snapshots | M3-SEMANTIC-STATE | **BLOCKED** | 参考解释器输出非 frozen state oracle（v6 §24.22） |
| Expected StateDigest values | M3-STATE-DIGEST | **BLOCKED** | 无正式 StateDigest 构造；投影 digest 仅内部 |
| Expected recovery outcomes | M5-CHECKPOINT | INTERNAL_ONLY | crash matrix 为进程内不变量证据，非 frozen recovery oracle |

验证类纪律：静态 corpus（ACE1/digest/IR/registry/opcode static+scenario）为
GOLDEN_FROZEN；P4–P9 链为 REFERENCE_EXECUTABLE/INVARIANT_VERIFIED；
DURABLE_VERIFIED/PRODUCTION_VERIFIED 当前为零行，校验器对无后端的此类声称
直接 RCV-025 拒绝。

## 9. E2E 覆盖分类（任务 §9，纠正 P9 Chain A 标签）

| chain | class | 实际覆盖 |
|---|---|---|
| P2-OPCODE-SCENARIO-65 | REFERENCE_EXECUTABLE | 33 可执行 / 32 draft-blocked 场景 |
| P5-CRASH-MATRIX | INVARIANT_VERIFIED | 14 个进程内 crash 点 + failpoint 清单 |
| P6-E2E-A-B | INVARIANT_VERIFIED | P4→P5→P6 成功链与 lost-worker/UNKNOWN 链 |
| P7-CHAINS-1-4 | INVARIANT_VERIFIED | signal/timer/child/tombstone，replay == checkpoint+tail |
| P8-CHAINS-1-4 | INVARIANT_VERIFIED | inclusion 公式、grant/dispatch/receipt、UNKNOWN、补偿 |
| **P9-CHAIN-A** | **COORDINATION_SEGMENT_VERIFIED** | **仅 governance→HFQ→placement→capacity reservation；止于 worker/effect/journal 之前，不得标 P4–P9_E2E_VERIFIED** |
| P9-CHAINS-B-E | INVARIANT_VERIFIED | 运营阻断、owner takeover、split-brain、failover+UNKNOWN |
| STATIC-CORPUS | GOLDEN_FROZEN | spec/conformance 下静态冻结 corpus |

真正的组合 E2E 补查结论：现有 P6/P7/P8 E2E 已通过复用 P5 store 与 P4 reducer
形成多阶段链（证据见各行测试），但全链仍受 M2/M4 机器 schema 缺失阻断；在
AFIDL 物化与 durable 后端获批前不存在无假适配层的完整 P4–P9 wire 级 E2E。

## 10. 维护规则（由校验器机器强制）

1. 新增合同必须带齐 §5 规定的全部登记字段（ContractRecord 全字段；注意与
   JournalEventEnvelope 的 15 字段审计是两个不同概念）、来源引用语法
   （`v6 §..` / `SPEC §..` / `P<n> §..`）与显式 blocking_reason，否则 RCV-002/RCV-006。
2. 合同总数钉在 52（EXPECTED_CONTRACT_COUNT）；任何增减都是受评审的显式漂移（RCV-003）。
3. 词汇绑定必须与 `af-spec::opcodes` 常量逐元素相等（RCV-008）。
4. 任何 FROZEN_MACHINE_DEFINED 声称必须同时具备已注册 AFIDL、字段冻结、
   GOLDEN_FROZEN、FROZEN_COMPATIBLE，否则一组 RCV-004/019/020 拒绝。
5. registry/staging 守卫：OPCODE area 出现、runtime-wire family 注册、
   runtime golden 非 draft_blocked 均为 RCV-014。
6. 投影 JSON 必须与嵌入清单字节一致（RCV-022）；P3 发布门三 blocker 由
   RCV-023 词法守卫独立保护。

---

## 11. P11 增补（2026-11-05）

- M2-JOURNAL-ENVELOPE 经 P11 §6 逐字审计：v6 §22.5 与 `af_durability::JournalEventEnvelope`
  均为 **15 字段**且名称/顺序一一对应；P10“14 字段”为文档缺陷，已在本文、P10 报告、
  spec-coverage §14 与嵌入清单（JSON 投影已重导）中纠正，代码与规范本无冲突。
- 第一批未注册机器合同草案落地于
  [`drafts/runtime-plan-journal/`](./drafts/runtime-plan-journal/)（plan/journal 两家族 +
  独立 oracle），由 `af-spec::runtime_drafts`/`runtime_oracle` 与 `spec-check runtime-drafts`
  机器校验；52 个 P10 合同 ID 与状态枚举零改名、零提权，聚合成熟度仍为 RELEASE_BLOCKED。
