# Runtime Plan/Journal Field-Level Normative Closure — P12

> **文档编号**：AF-FIELD-CLOSURE-P12@1
> **日期**：2026-11-05
> **状态**：**INTERNAL / NON-NORMATIVE / NOT A REGISTRATION SURFACE**
> **机器投影**：`docs/implementation/drafts/runtime-plan-journal/field-closure.draft.json`
> （schema `agentflow.internal.runtime-field-closure/1-draft`，字节级测试钉死）
> **纪律**：`FIELD_CLOSED != MACHINE_REGISTERED != CONFORMANCE_FROZEN != PRODUCTION_VERIFIED`。
> 本文件不分配 SpecificationId/RuleId/ABI/domain，不修改冻结制品，不打开任何发布门。

## 1. 闭包模型（任务 §3）

### 1.1 字段证据等级（封闭五值）

| 等级 | 含义 | 本轮使用 |
|---|---|---|
| `SOURCE_EXPLICIT` | 直接定位到权威规范/冻结机器制品/RATIFIED 决议 | event_type、journal_seq、PlanCore 四语义输入中的 semantics_version/lock_graph_digest |
| `SOURCE_DERIVED` | 多条已确认规范共同推出，必须列出推导前提 | event_key、execution_epoch、payload、3 个语义闭包/组件 pin 字段（均带 derivation_premises） |
| `IMPLEMENTATION_OBSERVED` | 仅证明现有 Rust 类型这样实现，不能据此分配 ABI | 多数 envelope 字段（event_id/run_id/source/target/causation/digest 等） |
| `UNSPECIFIED` | 无类型/可选性/基数/顺序/身份行为依据 | logical_time、committed_at |
| `CONFLICTED` | 两个权威来源未解决冲突 | 本轮无字段达到（NAMING-1 在事件名层处理，不污染字段层） |

### 1.2 十五项机器闭包条件（C01–C15）

Name / SemanticMeaning / MachineType / RequiredOptional / Cardinality /
DefaultMissingNull / VersionApplicability / ValidationConstraints /
AssignmentAuthority / CanonicalEncoding / IdentityDigestParticipation /
UnknownFieldHandling / CompatibilityImplications / NormativeSource /
IndependentOracleEligibility。不适用项必须给依据（NotApplicable + reason），
空字符串/占位/`Any` 伪装由 FCV-011/FCV-006 等拒绝。

### 1.3 闭包状态（封闭四值）与实测分布

| 状态 | 含义 | 实测数量（15 envelope + 4 plan 材料 + 22 事件） |
|---|---|---|
| `FIELD_CLOSED` | 规范证据 + 全部适用条件 CONFIRMED | **0**（canonical encoding C10 对所有草案字段为 BLOCKED） |
| `FIELD_PARTIAL` | 部分条件确认，其余显式阻断 | **17** |
| `FIELD_BLOCKED` | 核心语义条件（MachineType/CanonicalEncoding/IdentityDigest/SemanticMeaning）未决 | **24** |
| `FIELD_CONFLICTED` | 证据冲突 | 0 |

`FIELD_CLOSED` 为零是诚实结果而非工具缺陷：所有 wire 字节布局与 digest inclusion
尚无规范冻结；评估器对合成的全 CONFIRMED + SOURCE_EXPLICIT 记录可正确给出 FIELD_CLOSED
（测试证明机制有效），对 IMPLEMENTATION_OBSERVED 证据则拒绝闭包。

## 2. PlanCore / LockGraph（任务 §4）

### 2.1 Digest Material Manifest（两份，domain 零新增）

| domain | payload schema version（实现 DRAFT） | 包含组件（确定序） | 排除对象（9 类） | golden 资格 |
|---|---|---|---|---|
| `plan-core` | `af-compiler/plan-core-payload@1` | semantics_version → semantic_ir_digests（count 前缀）→ lock_graph_digest → component_pins（count 前缀） | SourceMap、BuildReport/CompileReport、CompilerDiagnostic、UI 字段、WorkerId、RegionId、CredentialLease、physical endpoint、capacity | 否 |
| `lock-graph` | `af-compiler/lock-graph-payload@1` | edge target digests + 每边依赖 digest（排序） | 同上 9 类 | 否 |

### 2.2 双向变异实证（af-compiler 新增 6 个 `p12_*` 测试）

- **Semantic-preserving**：相同冻结输入重编译，PlanCore 与 LockGraph digest 均不变；
  既有 table/source 顺序置换测试证明展示层重排不动语义摘要。
- **Semantic-changing**：改变 AWAIT correlation（冻结 dataflow 字段）→ plan digest 变化且
  `verify_locked_rebuild` 失败；相同字节在 plan-core/lock-graph 两 domain 下摘要不同。
- **排除边界可执行化**：PlanCore 公开面仅 digest/semantics_version/semantic_closure/
  component_pins/lock_graph_digest/publishable，无任何 SourceMap/物理对象访问器。
- **发布门**：`publishable()` 仍无条件返回三个冻结 blocker token，P12 未改一行门控代码。

## 3. JournalEventEnvelope 十五字段权威（任务 §5）

### 3.1 权威分类（Candidate/Canonical/Platform/Replay/Digest）

| 字段 | 证据 | 权威类别 | 身份角色 | 闭包状态 |
|---|---|---|---|---|
| event_id | IMPLEMENTATION_OBSERVED | CANONICAL_ACCEPTANCE_ASSIGNED | EVENT_ID | BLOCKED（派生算法/wire 未冻结） |
| event_key | SOURCE_DERIVED（2 前提） | CANDIDATE_ORIGINATED | EVENT_KEY | PARTIAL |
| run_id | IMPLEMENTATION_OBSERVED | CANDIDATE_ORIGINATED | RUN_EPOCH_BINDING | BLOCKED |
| execution_epoch | SOURCE_DERIVED（2 前提） | CANDIDATE_ORIGINATED | RUN_EPOCH_BINDING | PARTIAL |
| journal_seq | SOURCE_EXPLICIT | CANONICAL_ACCEPTANCE_ASSIGNED | JOURNAL_SEQ | PARTIAL |
| event_type | SOURCE_EXPLICIT（22 名封闭 + fail-closed） | SEMANTIC_REPLAY | NONE | PARTIAL |
| payload_schema_version | IMPLEMENTATION_OBSERVED（内部 1-draft） | PLATFORM_OPERATIONAL | NONE | BLOCKED |
| logical_time | **UNSPECIFIED** | CANONICAL_ACCEPTANCE_ASSIGNED | NONE | BLOCKED |
| source | IMPLEMENTATION_OBSERVED | CANDIDATE_ORIGINATED | NONE | BLOCKED |
| target | IMPLEMENTATION_OBSERVED | CANDIDATE_ORIGINATED | NONE | BLOCKED |
| causation | IMPLEMENTATION_OBSERVED | CANDIDATE_ORIGINATED | NONE | BLOCKED |
| payload | SOURCE_DERIVED（22 族 + reducer） | SEMANTIC_REPLAY | NONE | PARTIAL |
| payload_digest | IMPLEMENTATION_OBSERVED（裸 SHA-256） | DIGEST_DEDUPE | NONE | BLOCKED（待 HashV1/ACE1 迁移） |
| dedupe_digest | IMPLEMENTATION_OBSERVED（无 domain） | DIGEST_DEDUPE | NONE | BLOCKED |
| committed_at | **UNSPECIFIED** | CANONICAL_ACCEPTANCE_ASSIGNED | NONE | BLOCKED（字段保留不删除） |

### 3.2 Candidate/Canonical 权威矩阵（AM-1..AM-8，可执行）

AM-1..AM-4 对四个 canonical-only 字段（journal_seq/event_id/logical_time/committed_at）
以 DCV-012 拒绝 candidate 伪造；AM-5 writer fence 为结构不可能（candidate 类型无该字段）；
AM-6 冲突 run/epoch → `DurabilityError::RunIdentityMismatch`；AM-7 未声明字段 →
parser `deny_unknown_fields`（DCV-001）；AM-8 未知 payload variant →
`DurabilityError::UnknownJournalContent`。

## 4. 22 事件 Payload 闭包（任务 §6）

- 5 个 unit/薄事件（RunStarted、Run 三个控制事件、MigrationApplied）为 FIELD_BLOCKED；
  其余 17 个为 FIELD_PARTIAL，共 39 个参考字段全部 REFERENCE_TYPE_ONLY，无一
  NORMATIVE_TYPE_KNOWN（CC-12 强制）。
- NAMING-1 七条映射保持 `wire_alias_authorized=false`；prose alias 出现在线事件位置即
  DCV-009；22 族封闭由 DCV-008 + RCV-008 双保险，第 23 事件/重复/删名均被拒。
- 安全负例（任务 §6.3）：TaskAttemptStarted 的 Started Barrier、ChildStarted 单父约束、
  EffectReceiptRecorded 的 dispatch 前置、TimerFired/SignalAccepted 的 canonical 路径、
  TaskAttemptLost generation、UNKNOWN 和解阻断均在 P6–P8 测试与本轮 AM/CC 规则中有机器对应；
  字段来源不足处一律 FIELD_BLOCKED，未借 P4 fixture 自定义 payload ABI。

## 5. 独立 Oracle 实证（任务 §7）

三层严格区分，Runner 实现在 `runtime_oracle.rs`：

| 层 | 执行内容 | verdict 数 | 结果 |
|---|---|---|---|
| FROZEN_STATIC | hash-v1-golden（9，Python hashlib 独立 expected）+ domain-separation（14，含互异检查）+ negative（15，DigestRef 拒绝） | 38 | 全 pass，Rust 原语与独立 Python expected 跨实现一致 |
| DRAFT_STRUCTURAL | 8 NEGATIVE（稳定 code 扫描）+ 4 INVARIANT（身份/决策/权威）+ 7 STATIC（registry/冻结词汇事实）+ 1 篡改 marker | 20 | 全 pass |
| RUNTIME_WIRE | 2 个 EXACT_DRAFT 明确标记 freeze-ineligible（`has_expected_bytes=false`） | 2 | 不计入 frozen exact |

- 独立性：expected 只来自冻结 corpus（文件 note 声明 Python hashlib 生成、禁止被测器重生成）
  与规范条文；tamper 测试改 corpus 副本必失败，provenance note 被删 → OCV-005。
- 漂移检测 ODV-001..009：field set/type/requiredness/variant/order/domain/identity/golden
  forgery/reference-as-normative 九类，对 baseline 与 candidate bundle 纯函数比较。
- 跨实现证据边界：仅冻结静态 schema（HashV1）有双实现；runtime wire 层无 oracle，
  状态为 UNVERIFIED 而非伪造通过。

## 6. 注册前置与 Readiness（任务 §9–§10）

- 编号需求复核（代码重算，非估算）：journal 76 = 15 envelope field_no + 22 variant_case +
  39 payload field_no；plan 9 记录；与 P11 基线一致（RRV-002 漂移守卫）。
- 可复用 AFIDL 原语：bool/uint32/uint64/string/option/list/bytes 等 13 项封闭清单，
  `ComputationOccurrence` 等复合类型无复用 basis → 必须新 record/variant。
- 全部 19 个字段记录在 C03/C10/C11 核心条件上 BLOCKED，`assert_not_numbering_ready`
  对每个记录返回 RRV-006；RRV-003 防止家族提前注册。
- P10 聚合成熟度仍为 **RELEASE_BLOCKED**，MACHINE_REGISTERED/CONFORMANCE_FROZEN/
  RUNTIME_VERIFIED 全为 0；FIELD_CLOSED 证据不改变任何 P10 合同状态。
