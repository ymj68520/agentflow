# SPEC 覆盖矩阵 — 整合版架构 SPEC → 代码实现追踪

> **文档编号**：AF-SPEC-COVERAGE-P1
> **建立日期**：2026-10-25（P1 阶段：SPEC 驱动的架构基线核验与 Canonical 基础实现）
> **入口规范**：`docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`
> **状态**：P1 建立、P2 增量更新（§4/§5）、P3 增量追加（§7）、P4 增量追加（§8）、
> P5–P9 增量追加（§9–§13）、P10 增量追加（§14 Runtime Machine Closure / Release Readiness）。
> 本矩阵将整合版 SPEC 的规范性内容映射到仓库既有实现、
> 机器规则注册表（`spec/registry/rules.json`）与测试。它**不**分配新的
> Session Rule ID（H1–RU20 等会话编号不是本仓库的可实现规则），也不修改
> 机器注册表；`AF-*` Rule ID 一律引用既有注册表条目。

## 0. 使用说明与证据纪律

- `normative_status` 取值遵循整合版 SPEC §0.2：
  `CONFIRMED-BASELINE`（v1 冻结规范已明确成型）/ `CONFIRMED-ROUND`（仅证明
  某轮获确认，无规则全文）/ `DERIVED`（架构归纳，不具冻结效力）/
  `TODO-RETRIEVE` / `TODO-ARTIFACT` / `TODO-DESIGN`。
- `implementation_status` 取值：
  `IMPLEMENTED`（代码与测试均已核查）/ `PARTIAL` / `NOT_IMPLEMENTED` /
  `BLOCKED` / `UNVERIFIED`。
- 标注 `IMPLEMENTED` 的每一行都给出可核查的模块符号与测试文件；测试期望值
  来自冻结 corpus（`spec/conformance/**`，由独立 Python 实现
  `tools/gen-conformance.py` 一次性生成），不是运行时由被测实现自证。
- 冲突处理：发现规范间不一致时在 §3 记录，不静默选取。

## 1. Canonical 基础（P1 范围核心）

| rule_id | source_section | normative_status | module | symbol | test | implementation_status | blocker |
|---|---|---|---|---|---|---|---|
| AF-ACE1-0001 | SPEC §4.2 / v6 §24.1「schema-directed」 | CONFIRMED-BASELINE | `af-core::encode` | `encode(shape, value)` | `tests/conformance_encoding.rs` | IMPLEMENTED | — |
| AF-ACE1-0002 | SPEC §4.2「deterministic UTF-8 JSON subset」 | CONFIRMED-BASELINE | `af-core::encode` / `af-core::decode` | encoder 无空白、decoder 拒绝空白/leading/trailing | negative corpus `dec/whitespace`、`dec/trailing-bytes` 等 | IMPLEMENTED | — |
| AF-ACE1-0003 | SPEC §4.2「机器数值规范化表示」/「JSON Number forbidden for machine identity fields」 | CONFIRMED-BASELINE | `af-core::primitive`、`af-core::decimal`、`af-core::value::Float64` | canonical 整数/decimal 解析、float64 位型 | primitive/collection golden + negative | IMPLEMENTED | — |
| AF-ACE1-0004 | SPEC §4.2「NFC 字符串规范化」 | CONFIRMED-BASELINE | `af-core::encode` | NFC 归一化 + 非 NFC 拒绝 | string golden（NFC 等价对） | IMPLEMENTED | — |
| AF-ACE1-0005 / 0006 / 0007 | SPEC §4.2「按 unsigned UTF-8 bytes 排序 key」「拒绝重复 key 和 NFC 等价重复 key」 | CONFIRMED-BASELINE | `af-core::encode` / `af-core::decode` | map/record key 归一化、排序、重复拒绝 | collection golden + negative `map/nfc-duplicate-key` 等 | IMPLEMENTED | — |
| AF-ACE1-0008..0012 | v6 §24.1「float64 hex / 禁 NaN/Inf / -0→+0 / base64url / timestamp-duration nominal」 | CONFIRMED-BASELINE | `af-core::value`、`af-core::base64url` | `Float64::from_bits`、严格 base64url、`Timestamp`/`Duration` nominal | primitive golden + negative | IMPLEMENTED | — |
| AF-ACE1-0013 | Decision Register OQ-3/OQ-4（仓库正式决定，v1 pre-release artifact revision 2） | CONFIRMED-BASELINE（仓库裁定层级） | `af-core::encode` / `af-core::decode` | Option 显式 tagged `{"none":null}`/`{"some":v}`；嵌套 option 合法 | collection golden + negative（含 10 条嵌套 option golden） | IMPLEMENTED | — |
| AF-ACE1-0014 | SPEC §4.2「未知 durable semantic field/variant 必须 fail closed」 | CONFIRMED-BASELINE | `af-core::encode` / `af-core::decode` | closed enum/variant、unknown field/case 拒绝 | negative corpus | IMPLEMENTED | — |
| AF-DIGEST-0001 | SPEC §4.3 / v6 §24.1 公式原文 | CONFIRMED-BASELINE | `af-core::digest::hash_v1` | `SHA256("AF\0" \|\| domain \|\| "\0" \|\| payload)` | `spec/conformance/digest/hash-v1-golden.json`（17 例，独立 Python 生成） | IMPLEMENTED | — |
| AF-DIGEST-0002 | v6 §24.1 域分隔 | CONFIRMED-BASELINE | `af-core::digest::hash_v1` | 两个 NUL 分隔符逐字节复现 | hash golden + `tests/conformance_digest.rs` | IMPLEMENTED | — |
| AF-DIGEST-0003 | v6 §24.1「SHA-256 only」 | CONFIRMED-BASELINE | `af-core::digest::DigestAlgorithm` | 单算法封闭枚举 | negative `digest/unknown-algorithm` | IMPLEMENTED | — |
| AF-DIGEST-0004 | SPEC §4.3「Digest Domain 版本化注册管理」 | CONFIRMED-BASELINE | `af-core::digest::DigestRef`、`spec/tables/hash-domains.json` | domain 终身保留、封闭注册、drift 检查 | `tests/conformance_digest.rs`（registry drift） | IMPLEMENTED | — |
| AF-DIGEST-0005 | v6 §24.1 / hash-v1.md §5 | CONFIRMED-BASELINE | `af-core::digest::DigestRef::from_parts` | 64 位小写 hex 严格校验 | negative `digest/uppercase-hex` 等 7 例 | IMPLEMENTED | — |
| AF-DIGEST-0006 | hash-v1.md §4 | CONFIRMED-BASELINE | `DigestDomain` 枚举 + `spec/tables/hash-domains.json` | 14 domain 封闭 registry，镜像 drift 测试 | `tests/conformance_digest.rs` | IMPLEMENTED | — |
| AF-DIGEST-0007 | hash-v1.md §6（不同 domain 相同 payload 不得混同） | CONFIRMED-BASELINE | `af-core::digest` | 全 registry 域分离 | `spec/conformance/digest/domain-separation.json` + property test | IMPLEMENTED | — |
| ID-CLASSES-5（矩阵标签，非注册表 ID） | SPEC §4.1 / v6 §22.3 五类身份 | CONFIRMED-BASELINE | `af-core::identity`（P1 新增） | `IdentityCategory`、五个封闭 marker（`StableLogical`/`ImmutableRevision`/`ContentDigest`/`RuntimeOccurrence`/`AuthorityLease`） | `tests/identity_categories.rs` + compile_fail doctest + 三 crate 类别声明测试 | PARTIAL（见 §2.1 分类现状） | Occurrence/Authority/Revision 类型的实现属于后续 runtime/publishing 阶段 |
| ID-DERIVED-RULES | v6 §22.3「Name/Stable ID/Content Digest 三字段分离」「禁止一个 hash ID 承担全部职责」 | CONFIRMED-BASELINE | `af-core::identity`（类型层强制） + `af-contract::model::ComponentIdentity`（身份不含 digest 字段） | `require_category`/`category_name` 编译期门禁 | identity compile_fail doctest、`af-idl`/`af-contract`/`af-semantic` 类别测试 | IMPLEMENTED（既有已实现类型范围） | — |
| ID-NAMESPACE-SEP | v6 §22.3「(name,version) 解析到 immutable digest」与 §24.1「Opaque ID prefix 集中登记」 | CONFIRMED-BASELINE | `af-idl::specification::SpecificationId`、`af-core::DigestDomain` | logical 坐标 ≠ digest domain 字符串（双向拒绝） | `af-idl specification::tests::is_a_stable_logical_identity_never_a_digest_coordinate` | IMPLEMENTED | — |
| ID-COMPONENT-REF | phase-04b0b-identity-decisions.md B0B-D1（`ComponentRef`/`ContractVersion`） | DERIVED（该文档自我声明 NON-NORMATIVE DESIGN PROPOSAL） | — | — | — | NOT_IMPLEMENTED | 等待组件发布阶段的正式规范与 AFIDL 物化 |
| ID-DEADLINE-REF | v6 §13.2「`name@version` 发布后唯一映射 immutable digest」 | CONFIRMED-BASELINE | — | — | — | NOT_IMPLEMENTED | 依赖包发布/registry 阶段 |

## 2. 分类现状（SPEC §4.1 五类身份逐类核对）

### 2.1 每类现状

| 身份类别 | 对象类（v6 §22.3） | 现有类型证据 | implementation_status |
|---|---|---|---|
| Stable Logical Identity | Entity | `af-contract::model::ComponentIdentity`（`(catalog,name)`，无 digest 字段）、`af-idl::specification::SpecificationId`（`namespace@major`） | IMPLEMENTED（类型边界 P1 已补：类别声明 + 编译期门禁） |
| Immutable Revision Identity | Revision | 仅有 non-normative 设计（phase-04b0b B0B-D1 的 `ComponentRef`/`ContractVersion`）；无实现类型 | NOT_IMPLEMENTED（BLOCKED 于发布阶段规范） |
| Content Digest | Artifact | `af-core::digest::DigestRef`、`af-semantic::types::DigestRefValue`（AFIDL 表示，固定 type-schema domain） | IMPLEMENTED |
| Runtime Occurrence Identity | Occurrence | Run/Epoch/ScopeInstance/Invocation/Attempt 类型不存在（runtime 为后续阶段；`af-core` lib.rs 明确声明不含 runtime） | NOT_IMPLEMENTED（后续阶段） |
| Authority / Lease Identity | Authority | RunAuthorityEnvelope/AttemptLease/DispatchFence 等不存在 | NOT_IMPLEMENTED（后续阶段；且 J/I 轮 AgentInstance/Session 规则原文待补录 → TODO-RETRIEVE-003） |

### 2.2 P1 对身份边界的增量（本轮新增代码）

1. `crates/af-core/src/identity.rs`：五类身份的封闭类型分类。五个 marker 为
   uninhabited enum（可命名、不可构造），`CategoryMarker` sealed —— 下游不能
   发明第六类；`IdentityCategory` 关联类型要求 marker，跨类别替代成为编译
   错误（compile_fail doctest 机器验证）。
2. 类别声明落位于类型所在 crate（orphan rule 约束）：`DigestRef`、
   `DigestRefValue` → ContentDigest；`ComponentIdentity`、`SpecificationId`
   → StableLogical。
3. 测试：`af-core/tests/identity_categories.rs`（4 例）、`identity.rs` 单元
   测试（2 例）、compile_fail doctest（1 例）、`af-idl`/`af-contract`/
   `af-semantic` 各 1 例类别与命名空间边界测试。
4. 明确不做：不新增 ID 分配、wire 格式、digest domain；Occurrence/
   Authority/Revision 类型留待其规范阶段（见上表 blocker）。

## 3. 架构一致性与冲突记录

### 3.1 冲突（不允许静默取舍）

| # | 冲突内容 | 涉及来源 | 当前处理 |
|---|---|---|---|
| C-1 | v6 §22.3 示例 digest 公式写作 `H("agentflow.plan.v1\0" + canonical_bytes)`，而仓库冻结实现为 `SHA256("AF\0" \|\| domain \|\| "\0" \|\| payload)`（14 domain registry） | v6 §22.3 vs v6 §24.1 + `spec/digest/hash-v1.md` + Decision Register OQ-10（RATIFIED） | 依 OQ-10 与 hash-v1.md：§22.3 的 `agentflow.plan.v1` 形式视为早期示意，被 §24.1 冻结公式覆盖。记录 supersedes 方向：OQ-10 → §22.3 示例。两个 NUL 分隔与域分离不变量（AF-DIGEST-0002/0007）保持等价 |
| C-2 | 整合版 SPEC §8 TODO-ARTIFACT-002 称 ACE1/digest golden vectors「待落地（双实现）」，但仓库已有 corpus（corpus_revision=2，Rust+Python 双实现） | SPEC §8 vs `spec/conformance/encoding|digest` + `docs/implementation/phase-01-canonical-encoding.md` | SPEC 整合滞后于仓库实物。矩阵按实物标 IMPLEMENTED；TODO-ARTIFACT-002 中「identity 向量」部分视为已完成，其余（StateDigest/Opcode/Journal corpus）仍 TODO-ARTIFACT。待四条会话原文核对时一并校订 SPEC |
| C-3 | Session 编号（H1–H7、I1–I9、… RU1–RU20）在整合版 SPEC §7 中仅为「确认范围」记录，不是规则全文 | SPEC §7 | 本矩阵不为其分配技术含义；恢复原文属 TODO-RETRIEVE-001/004，BLOCKED |
| C-4 | 新增 OPCODE rule area 需修改 `spec/tables/rule-areas.json`，而该文件是已注册规范源，其内容被冻结的 Analysis8 staging 快照（`spec/conformance/g01-native-source-staging/analysis8-specifications.json`，commit 1c25418「pin Analysis8 compatibility to exact registry snapshot」）按 sha256 固定；任何 registry 增长都会使 compiler semantics identity 降级为 Unregistered，连带 portable-root-export-revalidation 等 golden 向量失效（已由 af-computation raw_capture 测试失败实证，并经临时还原验证为唯一根因） | P2 registry 增量 vs 冻结 staging pin | **未静默取舍**：撤回 rule-areas/rules/specifications 三项 registry 变更（git checkout 还原），OPCODE 区域与 AF-OPCODE-0001..0015 的正式注册记为 BLOCKED；sheets/校验器/三层 corpus 全部保留（不依赖注册条目）。重物化 staging 快照属冻结制品兼容性事件，须用户授权后按 `tools/materialize-native-source-history.py` 流程执行 |

### 3.2 重复实现检查

- ACE1 与 HashV1 只有唯一实现路径（`af-core`）；各 contract crate 的
  canonical/digest 文件（如 `af-contract/src/digest.rs`、`af-flow/src/canonical.rs`）
  均调用 `af-core`，无第二套编码系统。P1 未新增任何平行 Canonical/Identity
  系统。
- `af-spec` 的 `DigestRefJson` 是 registry JSON 的解析形态，非第二套 digest
  语义。

### 3.3 兼容性

本轮新增代码全部为**增量**：新增模块/trait/impl/测试，无签名变更、无
corpus 变更、无 registry 变更（`spec/registry/**`、`spec/conformance/**`、
`spec/tables/**` 未触碰）。既有调用方（conformance 测试、下游 crate）不受
影响，由全量 gate 验证。

P3 增量（2026-10-25）：新增 `crates/af-compiler`（新 workspace member，
`Cargo.toml` 成员表与 `Cargo.lock` 相应更新；仅 workspace 内 path 依赖，
serde_json 仅 dev-dependency，无新外部依赖版本）。既有 crate 源码零改动；
spec/conformance、registry、staging、golden 全部未触碰（冲突 C-4 的三项
registry 文件保持 HEAD 原样）。

P4 增量（2026-10-25）：新增 `crates/af-reference-interpreter`（新 workspace
member；依赖仅 af-core/af-idl/af-ir/af-semantic/af-spec，dev-dep serde_json）。
既有 crate 源码零改动；spec/registry、spec/tables、staging、golden、P2 sheets
全部未触碰；P3 `PlanCore::publishable()` 门保持关闭且该 crate 不依赖
af-compiler（static_surface 断言）。

## 4. Runtime / Journal / Opcode / Authority（超出 P1 的映射基线；Opcode 行由 P2 更新）

| rule_id | source_section | normative_status | module | test | implementation_status | blocker |
|---|---|---|---|---|---|---|
| OPCODE-SHEETS-13（矩阵标签；AF-OPCODE-0001..0015 注册 **BLOCKED**，见 C-4） | v6 §22.4/§22.5/§22.8/§24.2/§24.10/§24.21；`spec/execution/opcode-normative-sheets-v1.md`（规范源，未注册为 specification——注册被 staging pin 阻断） | CONFIRMED-BASELINE（语义约束）/ 待机器级补全（missing_machine_fields 显式列出） | `af-ir::model` 封闭 13-opcode 集（case_no 冻结 ABI）+ `spec/tables/opcode-normative-sheets.json` 机器投影 | `crates/af-spec/src/opcodes.rs` 12 项静态检查 + `tests/opcode_sheets.rs` 22 项正反向测试 | **STATIC_VERIFIED / SCENARIO_SPECIFIED**（65 条场景向量结构校验 + 12 项静态 case 可执行）；**GOLDEN= draft_blocked**（TODO-ARTIFACT-003）；**RUNTIME_VERIFIED= 无** | Runtime 执行语义与 golden 待 Reference Interpreter（TODO-ARTIFACT-003）；正式 Rule 注册待 staging 重物化授权（C-4） |
| OPCODE-DECISIONS-CLOSED（矩阵标签，同上 BLOCKED） | v6 §24.21 五类决策 + §22.5 事件名映射 | CONFIRMED-BASELINE | `af-spec::opcodes::{INTERNAL_DECISIONS, DECISION_EVENT_MAP}` | machine_references_closed 检查 + broken_decision_event_mapping_fails 注入测试 | STATIC_VERIFIED（决策集封闭 + ComputationRetryDecision↔RetryDecision 映射机器强制） | 注册同 C-4 |
| OPCODE-LATCHED-NOT-TERMINAL（矩阵标签，同上 BLOCKED） | v6 §24.21 / §22.4 | CONFIRMED-BASELINE | sheets 共享段 `opcode-shared-terminal-rule` | 场景向量（timeout/parent-completing-until-child-closes 等） | SCENARIO_SPECIFIED | RUNTIME 待 TODO-ARTIFACT-003；注册同 C-4 |
| OPCODES-13（矩阵标签，P1 原行保留） | SPEC §2.3 / v6 §24.2 | CONFIRMED-BASELINE | `af-ir::model` 封闭 13-opcode 集（case_no 冻结） | af-ir 静态/一致性测试 | PARTIAL→P2 后：静态机器规范索引与三层 conformance 资料已就位；runtime 执行语义仍未实现 | TODO-ARTIFACT-003/004 |
| KERNEL-PRIMITIVES-5 | SPEC §2.1 | CONFIRMED-BASELINE | `af-ir`、`af-semantic` | semantic/IR conformance | PARTIAL（IR/契约层已实现，无 Runtime primitive 执行） | runtime 阶段 |
| RUNTIME-STATE-MATERIALIZE | SPEC §3.2「state=materialize(Plan,Baseline,Journal)」 | CONFIRMED-BASELINE | — | — | NOT_IMPLEMENTED | Journal/Reducer 阶段（TODO-ARTIFACT-003） |
| JOURNAL-EVENT-ENVELOPE | v6 §24.5（event_id/event_key/journal_seq 分离） | CONFIRMED-BASELINE | digest domain `journal-event-payload` 已预注册；P2 起 22 事件封闭族由 `JOURNAL_EVENT_FAMILY` 常量机器化（af-spec，源自 §22.5） | opcode 校验拒绝非冻结事件名 | PARTIAL（名字层封闭；payload schema 未物化） | Journal 阶段 |
| RUNTIME-COMMANDS-11 | v6 §24.10（11 个 Kernel Runtime Command） | CONFIRMED-BASELINE | `RUNTIME_COMMANDS` 常量（af-spec） + 逐 sheet runtime_commands 引用 | 未知 command 拒绝测试（unknown_runtime_command_fails） | STATIC_VERIFIED（名字层封闭） | Command payload/durable 协议属 Journal/Outbox 阶段 |
| STARTED-BARRIER | SPEC §3.4「TaskAttemptStarted 前 MUST NOT 执行 Effect」 | CONFIRMED-BASELINE | INVOKE sheet（invoke.inv.started-barrier）+ 场景 `opcode/scenario/invoke/started-barrier-blocks-effects` | scenario corpus | SCENARIO_SPECIFIED | runtime/worker 阶段 |
| AUTHORITY-PLANES-7 | SPEC 附录 A §25.6 | CONFIRMED-BASELINE | 契约行 crate（effect/resource/flow/usage/recovery/execution/failure）为 Security/Accounting 平面提供行类型 | 各 crate conformance | PARTIAL（契约层有；Coordination/Authority 运行时对象无） | runtime 阶段 |
| ACE1-CONFORMANCE-FORMAL | 任务 §5「不得宣称通过正式 ACE1 Conformance（除非冻结 corpus）」 | CONFIRMED-BASELINE | corpus 已冻结（corpus_revision=2） | — | IMPLEMENTED（仓库内正式 conformance 成立；跨实现双实现一致性由 Python 生成器一次性冻结，未见持续 CI 双实现） | 见 F-2 风险 |

### 4.1 P2 Opcode 制品索引（13/13 全覆盖）

| Opcode | case_no | Normative Sheet（md 锚点） | 机器投影 | 静态校验 | 场景向量 | Runtime Golden |
|---|---|---|---|---|---|---|
| INVOKE@1 | 1 | `opcode-invoke` | sheets[0] | ✅ | 5（含 Started Barrier 负例） | draft_blocked |
| AWAIT@1 | 2 | `opcode-await` | sheets[1] | ✅ | 5（含 early-signal mailbox） | draft_blocked |
| SEQUENCE@1 | 3 | `opcode-sequence` | sheets[2] | ✅ | 5 | draft_blocked |
| SELECT@1 | 4 | `opcode-select` | sheets[3] | ✅ | 5 | draft_blocked |
| PARALLEL@1 | 5 | `opcode-parallel` | sheets[4] | ✅ | 5（含 FAIL_FAST owned-closure） | draft_blocked |
| RACE@1 | 6 | `opcode-race` | sheets[5] | ✅ | 5（含 loser-effect 保留） | draft_blocked |
| ITERATE@1 | 7 | `opcode-iterate` | sheets[6] | ✅ | 5 | draft_blocked |
| RETRY@1 | 8 | `opcode-retry` | sheets[7] | ✅ | 5（含 occurrence 分离） | draft_blocked |
| TIMEOUT@1 | 9 | `opcode-timeout` | sheets[8] | ✅ | 5（含 journal-order 决胜） | draft_blocked |
| HANDLE@1 | 10 | `opcode-handle` | sheets[9] | ✅ | 5（含 Cancelled 不可捕获） | draft_blocked |
| SCOPE@1 | 11 | `opcode-scope` | sheets[10] | ✅ | 5 | draft_blocked |
| COMPENSATION_SCOPE@1 | 12 | `opcode-compensation_scope` | sheets[11] | ✅ | 5（含 UNKNOWN 先 reconcile、逆序补偿） | draft_blocked |
| CALL_SUBFLOW@1 | 13 | `opcode-call_subflow` | sheets[12] | ✅ | 5（含 ACK≠Started） | draft_blocked |

任务 §6 要求的 7 项高风险用例全部存在并由 `HIGH_RISK_CASES` 常量机器强制；
场景 corpus 计 65 条、静态 case 12 项、golden 清单 13 条全部 draft_blocked。
辅助验收维度（§10）：`STATIC_VERIFIED` ✅、`SCENARIO_SPECIFIED` ✅、
`GOLDEN_FROZEN` ✗（明示阻断）、`RUNTIME_VERIFIED` ✗。仓库正式状态枚举
（specifications.json 的 draft/frozen）未替换：opcode-sheets 规范登记为
`draft`。

## 5. TODO Register 镜像（SPEC §8 → 本仓库状态）

| SPEC TODO | 本仓库对应 | 状态 |
|---|---|---|
| TODO-RETRIEVE-001..004 | 四条会话原文未入库；无 rule wording 补录 | BLOCKED（等待会话导出；不得自行假定条款） |
| TODO-ARTIFACT-001（AFIDL 全量） | AFIDL1 grammar + 17 个 .afidl 模块已物化并被 parser 解析（phase-02a..02c） | PARTIAL（以 `spec-check` 覆盖不变量为准；RunManifest/Journal 等后续模块 AFIDL 未出） |
| TODO-ARTIFACT-002（ACE1/digest/identity 向量 + 双实现） | encoding 4 corpus + digest 3 corpus，独立 Python 生成（corpus_revision=2） | PARTIAL（本 P1 范围内已完成；StateDigest/Opcode/Journal corpus 除外） |
| TODO-ARTIFACT-003（Pure Reference Interpreter） | 无 | NOT_IMPLEMENTED |
| TODO-ARTIFACT-004（13 Opcode normative sheet → conformance） | P2：md 规范源 + 机器投影 + 12 项静态检查 + 65 条场景向量 + 22 项正反向测试；执行语义 golden 全部 draft_blocked | **PARTIAL（SCENARIO_SPECIFIED）**——未达 IMPLEMENTED：全量 Opcode 执行语义及 Runtime Golden 未验证（依赖 TODO-ARTIFACT-003） |
| TODO-ARTIFACT-005/006 | 无 | NOT_IMPLEMENTED |
| TODO-DESIGN-001/002 | vNext 边界已在附录 A §25.4 冻结 | OPEN/DEFERRED（不纳入开发） |

## 6. 维护规则

- 本矩阵由 P1 建立；后续阶段在完成规则落地时**增量更新**对应行，并保留
  supersedes 记录（§3.1 格式），不得静默改写历史状态。
- 新增 `AF-*` Rule ID 只能通过 `spec/registry` 的正式注册流程（含
  `spec-check` 覆盖不变量），本矩阵不产生注册表条目。

## 7. Compiler / Plan 静态闭包（P3 追踪，2026-10-25）

新增 crate `crates/af-compiler`：单一静态编译管线
`af_compiler::compile_static`（6 个可辨识阶段），消费显式冻结输入
（`CanonicalIR + ResolutionSnapshot + semantics version` + 类型/契约
universe + P2 sheets 投影），不读 mutable registry pointer、不触文件系统。
检查矩阵（任务 §14 D）：

| rule_id（矩阵标签） | source_section | normative_status | code_symbol | test | implementation_status | blocker |
|---|---|---|---|---|---|---|
| CANON-IR-CHECK | v6 §22.2 / §24.2（9 项有序校验） | CONFIRMED-BASELINE | 复用 `af_ir::SemanticIrDocument::check`（管线阶段 canonical_validation） | 79 条 semantic-ir 负 corpus 全量扫过：每例 plan Blocked 且诊断含冻结 error_kind | **IMPLEMENTED / STATIC_VERIFIED**（复用既有权威检查，未造第二套） | — |
| CANON-IR-STRUCTURE | §22.2「Control Tree + Scoped Dataflow + Contract Tables」 | CONFIRMED-BASELINE | `af_ir` model + `CompilerInput` | 同上 + `tests/compiler_pipeline.rs` 正例 | IMPLEMENTED（复用） | — |
| TYPE-SCOPE-DOMINANCE | v6 §14.2（sibling 隔离、支配、loop-carried 显式演化） | CONFIRMED-BASELINE | 复用 `CheckedIrDocument::analyze_dataflow`（阶段 scoped_dataflow） | 37 条 semantic-dataflow 负 corpus：DATAFLOW_FAILED 且 kind 匹配 | **IMPLEMENTED / STATIC_VERIFIED**（复用） | — |
| EXPRESSION-CLOSURE | v6 §14.3 / §22.2（pure/bounded/deterministic/versioned） | CONFIRMED-BASELINE | 15 变元封闭 Expression AST（af-semantic，构造性封闭）；无新执行器 | 入口负例（未知字段/未代表对象拒绝）+ metamorphic digest 等值 | IMPLEMENTED（结构保证） | — |
| SEMANTIC-REFS-EXACT-PIN | §24.2「Plan 关闭所有 registry resolution」 | CONFIRMED-BASELINE | `check_semantic_refs`/`check_schema_refs`（管线内执行） | `an_unresolved_latest_semantic_reference_fails_closed`、`an_unresolvable_schema_pin_fails_closed` | IMPLEMENTED | — |
| COMPILER-PIPELINE-6-STAGE | v6 §14.4/§14.5（Resolution Shell 与 Pure Core 分离） | CONFIRMED-BASELINE（分层）/ DERIVED（阶段组织） | `af_compiler::plan::compile_static` + `Stage` 枚举 | `the_minimal_document_builds_a_plan_core`（stages_completed 全序断言） | **IMPLEMENTED / STATIC_VERIFIED** | — |
| OPCODE-SHEET-COMPILER-INTEGRATION | v6 §24.21 + P2 sheets（单一机器权威） | CONFIRMED-BASELINE | `af_compiler::sheets::opcode_sheet_closure`（身份交叉核验 + 12 条静态 invariant 绑定 + 义务划分） | `opcode_sheet_identity_drift_is_detected`（sheets 篡改→阻断）、`every_static_sheet_binding_resolves_in_the_real_artifact`（36 不变量划分完备） | **IMPLEMENTED / STATIC_VERIFIED**；无第二版 opcode 注册表 | 正式注册仍 BLOCKED（C-4） |
| STATIC-VERDICT-3STATE | v6 §14.6（PROVEN_SAFE / PROVEN_INVALID / RUNTIME_OBLIGATION） | CONFIRMED-BASELINE | `af_compiler::verdict::StaticVerdict::from_leaf_verdict`（四态→三态显式映射） | 正例断言 verdict/overall | IMPLEMENTED | — |
| RUNTIME-OBLIGATION-TEMPLATE | v6 §14.6 / §15.7 | CONFIRMED-BASELINE（概念）/ **机器 Schema 未冻结** | `RuntimeObligationTemplate`（sheet 不变量源 + 契约维度源；内存对象，非 wire ABI） | 正例断言义务非空 + RUNTIME_OBLIGATION 严重级；sheet 不变量全覆盖 | PARTIAL（义务 IDL BLOCKED → `PublishBlocker::RuntimeObligationTemplatesNotFrozen`） | Obligation 模板 AFIDL/payload 未物化 |
| LOCKGRAPH-STATIC-CLOSURE | §24.2「content-addressed、acyclic、locked rebuild 不许静默替换」 | CONFIRMED-BASELINE（闭包/无环/内容寻址）；包级 eligible-version/yank/revoked 无机器定义 | `af_compiler::lockgraph::LockGraph::build`（subflow 依赖闭包，`lock-graph` 域 digest；DFS 无环 + 闭合校验） | `the_subflow_dependency_closure_is_content_addressed_and_detects_substitution`（替换→digest 变化+locked 校验失败）、`a_declared_subflow_pin_missing_from_the_closure_blocks_the_plan` | **PARTIAL**：subflow 闭包层 IMPLEMENTED/PLAN_VALIDATED；包解析语义 NOT_IMPLEMENTED | `agentflow.resolver-semantics@1` 无 AFIDL/corpus 物化（任务 §5.2 只实现已冻结部分） |
| LOCKED-REBUILD-VERIFY | §24.2 | CONFIRMED-BASELINE | `PlanCore::verify_locked_rebuild`（五段比较，首个不一致命名） | 同上替换测试 + `recompiling_the_same_frozen_inputs_rebuilds_the_same_plan` | IMPLEMENTED（subflow 闭包范围） | — |
| PLAN-CORE-BUILD | §24.2「immutable + content-addressed + versioned durable state-machine program」 | CONFIRMED-BASELINE | `af_compiler::plan::PlanCore`（builder-only 构造）+ `PLAN_CLOSURE_CONDITIONS` 9 项 §8.1 关闭条件（逐条具名证据） | 正例 + `authoring_and_runtime_opcodes_are_unrepresentable` 等负例 | **PARTIAL → PLAN_BUILT**：身份/闭包/契约 pin 已建；完整 PlanCore 被显式 publish gate 阻断 | 见 PUBLISH-GATE |
| PLAN-CORE-DIGEST | §24.2/§24.3（WorkflowVersion pin 三 digest） | CONFIRMED-BASELINE（域注册）/ payload 布局 **DRAFT** | `plan-core` 域 digest（14 域 registry 既有条目首次生产使用）；仅冻结语义输入入 payload；SourceMap/诊断零通路 | metamorphic：表序置换 digest 不变、语义字段变化 digest 变化；重编译确定性 | **PARTIAL / PLAN_BUILT（未 GOLDEN_FROZEN）**：payload 组合为实现定义草案，不冻结为 golden、不序列化为公开 ABI | plan-core wire schema（AFIDL 模块）未物化 → `PublishBlocker::PlanCoreWireSchemaNotFrozen` |
| WORKFLOWVERSION-IDENTITY-SEP | §24.3 | CONFIRMED-BASELINE | SemanticIRDigest（af-ir）/ LockGraphDigest / PlanCoreDigest 三者独立字段与独立域，未合并为单一 hash | 正例字段断言 | PARTIAL（WorkflowVersion 对象本身 NOT_IMPLEMENTED） | 发布阶段 |
| PUBLISH-GATE-SEPARATION | v6 §14.7（Compile≠Publish≠Deploy≠Admission） | CONFIRMED-BASELINE | `PlanCore::publishable`（3 项机器定义 blocker，恒关闭） | 正例断言 blocker 全集 | IMPLEMENTED（gate 保持关闭） | blocker 解除依赖后续阶段机器制品 |
| COMPILER-DIAGNOSTICS | v6 §14.8（4 严重级 + code + 位置 + 关联） | CONFIRMED-BASELINE（结构）/ 编号为 crate 本地 kind（**不新分公共 ABI 号**） | `CompilerDiagnostic` + `Severity::{Error,Warning,Advisory,RuntimeObligation}` + `SemanticLocation` | 正/负例断言 code、severity、关联 sheet invariant | IMPLEMENTED | — |
| SOURCEMAP-SEMANTIC-LEG | v6 §14.8「Executable Op → Canonical Node → Authoring」 | CONFIRMED-BASELINE（要求） | `SemanticLocation`（computation + opcode 坐标，编译失败定位语义对象） | 负例诊断位置断言 | **PARTIAL**：语义节点段 IMPLEMENTED；Authoring 段 BLOCKED（plan_lowering 语义角色冻结为 model_missing/not_formalized，仓库无 Authoring 层） | Authoring 层与其规范（不在 v1 冻结集内自行发明） |
| RESOLUTION-SNAPSHOT-REUSE | §24.2「content-addressed ResolutionSnapshot」 | CONFIRMED-BASELINE | 复用 `StaticComputationResolutionSnapshot`（fresh resolution 由调用方完成，纯核只读） | 管线正/负例（含 leaf 全维证明与义务提取） | **PARTIAL**：快照本身仍是 process-local identity（既有行为，未改）；内容寻址经 LockGraph 层落地 | Snapshot digest 化需其自身机器定义（未冻结，未擅自扩展） |
| RESOLVER-PACKAGE-SEMANTICS | §24.2（eligible-version per edge、多版本共存、Yank/Revoked 分离） | CONFIRMED-BASELINE（文字）/ 无机器定义 | — | — | NOT_IMPLEMENTED | 任务 §5.2 禁止在缺机器定义时实现；待 resolver 阶段 |
| AUTHORING-IR | v6 §14.1（Authoring 层允许 Hole/Macro/...） | CONFIRMED-BASELINE（分层）/ 无机器定义 | — | `plan_lowering` 角色冻结 model_missing（af-portable orders、af-computation input_source） | NOT_IMPLEMENTED（by design；编译器入口以类型封闭代替） | TODO-ARTIFACT（Authoring AFIDL 未出） |

### 7.1 P3 测试与回归证据

- 新增测试：`crates/af-compiler/tests/compiler_pipeline.rs` 15 项
  （正例 2、metamorphic 2、入口负例 2、管线负例 3、sheet 绑定 1、
  负 corpus 扫描 2——79+37 条独立期望、subflow 闭包 2）+
  `tests/static_surface.rs` 6 项（依赖集、纯度、digest 域、无第二
  opcode 注册表、无 runtime truth、无公开序列化面）。
- 回归：P1（ACE1/HashV1/identity）、P2（opcode sheets 22 项）、af-ir/
  af-semantic/af-contract conformance、af-computation（含 Analysis8
  staging identity 与 raw_capture 链）、spec-check（531 规则、0 交叉
  引用错误）全部保持通过；两机（本地镜像与 fwq）文件 md5 一致。
- 未冻结字段：P2 的 28 处 `missing_machine_fields` 与 13 条 draft_blocked
  golden **原样保留**；P3 未填充任何 microstep/Journal payload/Recovery
  判定/T acceptance 字段，未新增 Runtime Command/Decision/ID 派生 ABI。

## 8. Pure Reducer / Reference Interpreter（P4 追踪，2026-10-25）

新增 crate `crates/af-reference-interpreter`：单进程、单线程、纯确定性的
参考解释器（TODO-ARTIFACT-003 的参考实现），用于未来生产 Reducer 的独立
交叉验证。读入仅限显式冻结输入；无网络/Worker/Effect/DB/Scheduler/Policy/
Secret/clock/random。所有状态与命令均为 **reference/test-only 内部表示**，
不是 durable wire ABI。

| rule_id（矩阵标签） | source_section | normative_status | code_symbol | test | implementation_status | blocker |
|---|---|---|---|---|---|---|
| REF-API-PURE-STEP | v6 §22.8 / §14.5（step(Plan,Profile,State,Event?)） | CONFIRMED-BASELINE | `reducer::step` + `CompilerInput` 等价物 `ReferencePlanInput`（`ReferenceProfile`） | `reference_semantics.rs` 21 项（含确定性 A 组） | **IMPLEMENTED / REFERENCE_EXECUTABLE** | — |
| REF-STATE-3-LAYER | v6 §22.7/§24.7（SemanticExecutionState / DurableExecutionRefs / MaterializationCache 分离） | CONFIRMED-BASELINE | `ReferenceSemanticState`（仅 continuation state）；无 Worker/Region/Lease/Quota/Credential/ACK 字段 | `static_surface.rs::no_production_runtime_object_is_created` | **PARTIAL**：参考侧 State 已建；DurableExecutionRefs/MaterializationCache 属 P5 持久化 | P5 Journal/Checkpoint |
| REF-LIFECYCLE-3PHASE | v6 §24.7（ACTIVE→COMPLETING→TERMINAL；latched ≠ terminal） | CONFIRMED-BASELINE | `LifecyclePhase`、`latched_forward_outcome` | 正例/负例；PARALLEL fail-fast、RACE、TIMEOUT、COMPENSATION_SCOPE 各自的 COMPLETING 断言 | **IMPLEMENTED** | — |
| REF-SCOPE-OWNERSHIP | v6 §24.7（terminal owner ⇒ no active owned child；v1 无 detach） | CONFIRMED-BASELINE | `ComputationInstanceState.parent` + 不变量 `owned_children_closed_before_terminal` | `invariant_groups.rs`（注入负例） | **IMPLEMENTED**（结构边界；无 Authority Engine，不生成授权） | — |
| REF-OCCURRENCE-IDENTITY | v6 §24.7（ComputationInstanceId = derive(RunId,Epoch,PlanOpId,OccurrencePath)） | CONFIRMED-BASELINE（语义）/ **字节算法未冻结** | `ComputationOccurrence` + `OccurrencePath`（branch/iter/occ 三类确定序号）+ P1 `IdentityCategory`（RuntimeOccurrence） | `state::occurrence_identity_is_runtime_occurrence` | **PARTIAL**：类型边界与语义唯一性已实现；最终 ID 编码未冻结（未擅自定义） | ID 派生 ABI 未物化 |
| REF-QUIESCENCE | v6 §22.8（run-to-quiescence + 显式进展防护） | CONFIRMED-BASELINE | `run_to_quiescence` + `MAX_MICROSTEPS` → `ReducerError::NonTerminating` | 全部正例；P4 开发期实测捕获过真实非终止缺陷（retire 缺陷）并修复 | **IMPLEMENTED**（零进度即报错，不静默终止） | — |
| REF-EXPANSION-ORDER | v6 §22.8（Sequence lexical / Parallel-Race canonical / Foreach ascending / Retry increasing / Compensation reverse） | CONFIRMED-BASELINE | 各 transition 中的序号来源 | sequence/race/iterate/retry/compensation 各自测试 | **IMPLEMENTED**（逻辑创建顺序，非物理完成顺序） | — |
| REF-DECISIONS-5 | v6 §24.6/§24.21（仅五类 Internal Decision） | CONFIRMED-BASELINE | `InternalDecisionProposal::new`（对照 `INTERNAL_DECISIONS` + `DECISION_EVENT_MAP`） | `state_tests::decision_proposal_validates_against_the_frozen_map`（含 ComputationRetryDecision→RetryDecision 非对称映射） | **IMPLEMENTED**（无法构造第六类） | — |
| REF-LIVE-REPLAY | v6 §24.6（Live compute→record；Replay compute→verify recorded） | CONFIRMED-BASELINE | `replay::replay_turn` + `verify`（先独立计算再比较） | `replay_verifies_recorded_decisions_and_rejects_missing_wrong_and_extra`（正确/缺失/错误/多余/非 decision/稳定性） | **IMPLEMENTED**（`REDUCER_DECISION_MISSING/EXTRA/DIFFERENT`） | 真实 AppendTurn 属 P5 |
| REF-COMMAND-INTENT | v6 §24.10（11 类 Kernel Command；ACK≠Fact） | CONFIRMED-BASELINE | `RuntimeCommandIntent::new`（对照 `RUNTIME_COMMANDS`）+ `CommandPayload` | `command_intents_come_from_the_closed_eleven_only`；ACK 在类型上不可表达 | **IMPLEMENTED**（意图层；不派发） | Outbox/Handler 属 P5 |
| REF-INVARIANT-CHECKER | v6 §22.7 StateInvariantChecker（14 项） | CONFIRMED-BASELINE（项目）/ DERIVED（逐条清单） | `invariants::check`（非 debug-only，每 Turn 后运行） | `invariant_groups.rs` 12 项（正例 1 + 注入负例 11） | **IMPLEMENTED** | — |
| REF-EVENT-FIXTURE | SPEC 任务 §9.1（只输入已接受 canonical fact；EventKey/seq/type 分离） | CONFIRMED-BASELINE（结构）/ payload **未冻结** | `ReferenceEvent` + `EventPayload`（22 族封闭）+ `apply_event` | 全测试；`JournalSeqViolation`/`EventKeyConflict` 负例 | **PARTIAL**：typed fixture IMPLEMENTED；Journal Envelope payload AFIDL 未物化（不声明处理生产 Journal） | Journal payload schema（P5） |
| REF-CLOSED-VOCAB | v6 §22.5/§24.5（事件族 canonical 名称） | CONFIRMED-BASELINE | `JOURNAL_EVENT_FAMILY`（af-spec）消费 | `static_surface.rs::the_closed_vocabularies_are_consumed_not_redeclared` | **IMPLEMENTED**（无第 23 族、无 WaitMatched/HandleCaseChosen） | §22.5 与 §24.5 的表面命名差异见 P4 报告 §B |
| REF-NO-WIRE-ABI | SPEC 任务 §12（禁止自造 State/Journal/Plan wire ABI） | CONFIRMED-BASELINE | 全 crate 无 Serialize/Deserialize/serde_json/DigestDomain | `static_surface.rs::there_is_no_wire_abi_or_second_hash_path` | **IMPLEMENTED** | — |
| REF-PUBLISH-GATE-UNTOUCHED | P3 `PlanCore::publishable()` 保持关闭 | CONFIRMED-BASELINE（P3 结论） | 该 crate 不依赖 af-compiler；无 publishable 调用 | `static_surface.rs::the_p3_publish_gate_is_not_bypassed` | **IMPLEMENTED**（门未改、未绕） | PublishBlocker 同 P3 §7 |
| REF-SCENARIO-REGISTRY | SPEC 任务 §11（65 场景逐条记录，不得伪造覆盖） | CONFIRMED-BASELINE（结构） | `tests/scenario_registry.rs`：33 executable / 32 draft_blocked，逐条给阻断理由 | 3 项（分类完备性、13 opcode 覆盖、无自证映射） | **PARTIAL（33/65 REFERENCE_EXECUTABLE）** | 其余 32 条依赖未冻结机器字段 |
| REF-GOLDEN | SPEC 任务 §12（不得将参考输出写入冻结 golden） | CONFIRMED-BASELINE | 未产生任何 golden 文件；P2 `runtime-golden.json` 保持 13×draft_blocked | 无写入路径 | **BLOCKED（按规范保持）** | TODO-ARTIFACT-003 + 独立核对 + 授权 |

### 8.1 13 Opcode 参考执行状态（任务 §8.4 状态词）

| Opcode | 状态 | 证据（测试） | 阻断 |
|---|---|---|---|
| INVOKE@1 | **REFERENCE_EXECUTABLE** | `invoke_attempts_are_contiguous_and_lost_attempts_never_rerun`（attempt 连续、lost→recovery→new attempt） | AttemptEnvelope 完整字段未冻结（`max_task_attempts` 为参考 profile 显式输入） |
| AWAIT@1 | **REFERENCE_EXECUTABLE** | `await_consumes_the_early_signal_without_armwait`（early mailbox、无 ArmWait、单次消费） | SignalAccepted payload schema |
| SEQUENCE@1 | **REFERENCE_EXECUTABLE** | `sequence_starts_one_child_at_a_time_and_success_gates_the_next` | 非子流终态事件名（sheets 已列 open field） |
| SELECT@1 | **REFERENCE_EXECUTABLE** | `select_chooses_exactly_one_case_and_fails_closed_outside_the_set` | 选择器越界错误分类未物化（参考用显式 FailClosed） |
| PARALLEL@1 | **REFERENCE_EXECUTABLE** | `parallel_all_aggregates_and_fail_fast_waits_for_children` | value-join 机器表；cancel 下发顺序规则 |
| RACE@1 | **REFERENCE_EXECUTABLE** | `race_first_terminal_wins_and_losers_are_cancelled_not_erased` | RaceWinnerChosen payload schema |
| ITERATE@1 | **REFERENCE_EXECUTABLE** | `iterate_materializes_the_snapshot_once_and_respects_the_bound`、`while_records_every_guard_decision_and_respects_the_budget` | FOREACH 快照机器形态；IterationGuardDecision payload |
| RETRY@1 | **REFERENCE_EXECUTABLE** | `retry_separates_occurrences_and_exhausts_the_budget`、`retry_with_positive_delay_arms_a_timer_and_waits_for_it` | delay→Timer 关系（参考实现标注 REFERENCE-INTERPRETATION）；RetryDecision payload |
| TIMEOUT@1 | **REFERENCE_EXECUTABLE** | `timeout_child_wins_by_journal_order_and_late_timer_is_inert`、`timeout_timer_wins_and_parent_waits_for_child_closure` | TimerFired payload；timer 与 child 启动的先后机器规则 |
| HANDLE@1 | **REFERENCE_EXECUTABLE** | `handle_matches_the_pinned_failure_and_never_catches_cancellation` | 静态 disjointness 校验锚点；matched-clause 机器 schema |
| SCOPE@1 | **REFERENCE_EXECUTABLE** | `scope_owns_its_child_and_closes_with_it` | attenuation 机器形态（Authority Plane 未物化） |
| COMPENSATION_SCOPE@1 | **REFERENCE_EXECUTABLE** | `compensation_preserves_the_forward_outcome_and_forbids_blind_runs`（逆序、UNKNOWN 阻断、forward outcome 保留） | compensation ledger/lifecycle 机器 schema |
| CALL_SUBFLOW@1 | **REFERENCE_EXECUTABLE** | `call_subflow_ack_is_never_started_and_terminal_requires_the_fact` | child admission mapping（§24.4）；ChildStarted/Terminal payload |

**明确未达成**：`GOLDEN_FROZEN`（未产生/未提升任何 golden）与
`PRODUCTION_VERIFIED`（无生产 Reducer/Journal/Worker）。按任务 §8.4，
13 个 Opcode 均可被参考解释器执行，不等于生产验证。

### 8.2 P4 与 P2 缺口、P3 阻断的对应

- P2 `missing_machine_fields`：P4 **一条未改**。实际扫描为 55 个 section 条目 /
  56 个字段字符串（P2 报告写「28 处」为聚合口径）；P4 报告 §B 记录该口径差异，
  并按 opcode 列出 `required_by / current_source / impact / blocked`。
- P3 `PlanCore`：未提升为可发布；参考层完全不依赖 af-compiler。
- TODO-RETRIEVE-001..004：仍 BLOCKED（未补写会话原文）。

---

## 9. Canonical Journal / AppendTurn / Outbox / Checkpoint & Recovery（P5 追踪，2026-10-25）

> 依据：任务 §4–§13；v6 §6、§22.5–§22.10、§24.5–§24.11、§24.18、§24.19。
> 实现载体：新 crate `crates/af-durability`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED 单进程事务模型，clone-and-swap 提交 + failpoint 注入）。
> 状态词为辅助验收维度，不替代既有正式状态；`DURABLE_VERIFIED` 一行未产生
> （无已批准持久化引擎，见 blocker）。

| source_rule | code_symbol | test | implementation_status | blocker |
|---|---|---|---|---|
| v6 §24.5 per-Run seq 连续（RunStarted=seq1，唯一 pre-owner 事件） | `JournalState::append_external`、`DurabilityStore::initialize_run` | `journal_gate::run_started_is_seq1_and_journal_continuous` | **MODEL_VERIFIED** | envelope/payload field-level AFIDL 未冻结（INTERNAL 编码，DRAFT 常量） |
| v6 §24.5 EventKey 去重（same key+same digest→Duplicate，保留原 identity/seq） | `JournalState::classify`、`AppendOutcome::Duplicate` | `journal_gate::event_key_duplicate_keeps_original_identity`、`concurrent_duplicate_eventkey_single_fact` | **MODEL_VERIFIED** | dedupe digest 字节布局未冻结（显式 `DedupeInput` 内部输入，与规范编码层分离） |
| v6 §24.5 EventKey 冲突 fail closed（禁 last-write-wins） | `JournalState::classify` → `DurabilityError::EventKeyConflict` | `journal_gate::event_key_conflict_fails_closed`、`crash_matrix::crash_14` | **MODEL_VERIFIED** | — |
| v6 §24.5 跨 Run 命名空间隔离 | `RunIdentity`、`DurabilityStore::offer_candidate` | `journal_gate::cross_run_ingress_rejected` | **MODEL_VERIFIED** | — |
| v6 §24.6 Canonical Acceptance Gate（head==processed 才接受；window∈{0,1}） | `AcceptanceGate::derive`、`DurabilityStore::admit_candidate` | `journal_gate::gate_window_legal_along_normal_flow`、`gate_closed_blocks_second_candidate` | **MODEL_VERIFIED** | — |
| 任务 §5.1 并发互斥（两 Candidate 不能同越 Gate；关闭期不给 seq；重复只承认一条） | `DurabilityStore::stage_admission`/`install_staged`（版本 CAS） | `journal_gate::two_concurrent_candidates_cannot_both_cross`、`concurrent_duplicate_eventkey_single_fact` | **MODEL_VERIFIED** | 单进程模型验证；非分布式 Writer Authority 证明 |
| 任务 §5.1 crash 后 Gate 状态可从权威数据恢复 | `AcceptanceGate::derive`（derived, never stored） | `journal_gate::gate_state_recoverable_after_crash` | **MODEL_VERIFIED** | — |
| v6 §24.5 Candidate 不得自带 EventId/Seq/logical_time/committed_at/writer identity | `ExternalSemanticCandidate`（字段结构性不存在） | `static_surface`（类型面）+ `journal_gate::cross_run_ingress_rejected` | **MODEL_VERIFIED** | — |
| v6 §24.6 AppendTurn 五元组原子提交 | `DurabilityStore::commit_turn`（clone-and-swap 单点提交） | `append_turn::append_turn_commits_five_components_atomically`、`no_partial_commit_on_mid_turn_crash`、`crash_matrix::crash_05` | **MODEL_VERIFIED** | 真实持久化后端未实现（§3.3 BLOCKED） |
| v6 §24.6 TurnId 幂等（same TurnId+same digest→IdempotentDuplicate） | `TurnProposal::commit_digest`、`commit_turn` 幂等分支 | `append_turn::turn_idempotent_duplicate_same_digest`、`crash_matrix::crash_06` | **MODEL_VERIFIED** | TurnId/TurnCommitDigest 字节推导未冻结（内部受限表示，未注册新 Digest Domain） |
| v6 §24.6 TurnId determinism violation | `DurabilityError::TurnDeterminismViolation` | `append_turn::turn_determinism_violation_different_digest` | **MODEL_VERIFIED** | 同上 |
| 任务 §6.1 拒绝 stale base / stale fence / 错误 processed seq / 跨 Run-Epoch | `commit_turn` 校验链（CAS→fence→gate 算术→Epoch） | `append_turn::{stale_base,stale_fence,wrong_processed_seq,cross_epoch_turn}_rejected` | **MODEL_VERIFIED** | — |
| 任务 §6.2 受限注入接口（非生产写入口；决策五类封闭） | `proposal::TurnBuilder`/`build_verified_proposal`、`InternalDecisionProposal::new` 复用 | `append_turn::decision_closure_enforced`、`cross_validation::turn_proposal_independently_verified_with_real_decision` | **MODEL_VERIFIED** | Production Reducer 未实现（接口按 §6.2 受限保留） |
| v6 §24.10 CommandId=derive(Run,Epoch,Slot)；same id+same payload→duplicate；different→CONFLICT | `outbox::CommandId::derive`、`OutboxState::create_for_turn` | `outbox_tests::command_conflict_rejected`、`transport_retry_same_command_many_deliveries` | **MODEL_VERIFIED** | Runtime Command Envelope / Outbox schema 未冻结（内部表示） |
| v6 §24.10 Dispatcher 只消费 committed Outbox（不得观察 State 自造命令） | API 形状（无 insert 通道）+ `DurabilityError::CommandUnknown` | `outbox_tests::commands_only_from_committed_outbox` | **MODEL_VERIFIED** | — |
| v6 §24.11 ACK 三值封闭；ACK≠Journal 事实、不推进 lifecycle | `AckKind`（类型不可转为 envelope） | `outbox_tests::ack_is_not_journal_fact` | **MODEL_VERIFIED** | Handler durable acceptance 仅模拟（§7.4 接口边界） |
| v6 §24.11 cancel-before-start tombstone / late start 不复活 | `HandlerTargetState::CancelTombstone`、`SimulatedHandler::accept` | `outbox_tests::cancel_before_start_tombstone` | **MODEL_VERIFIED** | 同上 |
| 任务 §7.3 Outbox 状态机（Pending/Dispatching/Delivered/Retryable/TransportTerminal） | `OutboxEntryState`、`mark_retryable`、`TransportTerminal` 拒绝 | `outbox_tests::{transport_retry_same_command_many_deliveries,stale_dispatch_generation_rejected}` | **MODEL_VERIFIED** | 持久化枚举服从未冻结机器定义 → 仅内部实现 |
| v6 §24.18 五种 generation 类型分离（Epoch/OwnerGeneration/WriterFence/DispatchGen/AttemptGen） | `fencing` 五个独立 newtype | `fencing::five_generation_kinds_are_distinct` | **MODEL_VERIFIED** | Lease/Fence wire definition 未冻结（存储事务模型内验证 CAS 规则） |
| v6 §24.18 ownership 线性化、代际单调不复用、stale 拒绝 | `RunOwnershipRecord::acquire`、`stage_ownership_acquire`/`install_staged` | `fencing::{ownership_generations_monotonic_never_reused,old_writer_before_takeover_visible_after_takeover_rejected,concurrent_ownership_acquire_linearized}` | **MODEL_VERIFIED** | 不宣称分布式 ownership authority |
| v6 §24.19 Checkpoint 权威优先级（Journal > Checkpoint） | `checkpoint::validate`/`select_best`、`recovery::full_replay` | `checkpoint_recovery::journal_alone_rebuilds_identically_without_checkpoints` | **MODEL_VERIFIED** | — |
| v6 §24.19 仅 committed turn boundary 创建；禁存 lease/fence/worker/credential | `create_checkpoint`（gate open 前置）；字段结构性不存在 | `checkpoint_recovery::checkpoint_requires_committed_boundary`、`static_surface::checkpoint_has_no_forbidden_fields` | **MODEL_VERIFIED** | Checkpoint schema 未冻结（INTERNAL 模型，`STATE_SCHEMA_IDENTITY` DRAFT 常量） |
| v6 §24.19 损坏/未知版本 checkpoint 回退；未知 Journal 事件 fail closed | `CheckpointRejection`、`Corruption::UnknownJournalVariant` | `checkpoint_recovery::unknown_checkpoint_version_falls_back_unknown_journal_fails_closed`、`crash_matrix::crash_10/crash_11` | **MODEL_VERIFIED** | — |
| 任务 §8.3 最高可验证 K≤N 选择 + tail 恢复 | `checkpoint::select_best`、`recovery::checkpoint_tail_replay` | `checkpoint_recovery::{full_replay_equals_checkpoint_tail_over_multi_turn_scenario,checkpoint_persist_crash_falls_back}` | **MODEL_VERIFIED** | — |
| 任务 §9/§12.4 Crash Matrix（14 故障点 + 实际故障注入） | `Failpoint`×8 + `Corruption`×4 | `crash_matrix::crash_01..crash_14`（每行五字段记录） | **RECOVERY_VERIFIED（模拟环境口径）** | 跨进程 durable recovery 未验证（内存模型边界，§9 明示） |
| 任务 §11 P4 交叉验证（step/verify/invariants 复用；full replay vs checkpoint+tail） | `recovery`（replay_turn/verify/check_invariants 复用）、`SemanticStateProjection` | `cross_validation::same_plan_baseline_journal_rebuilds_identically`、`tampered_decision_fails_recovery_replay` | **MODEL_VERIFIED** | StateDigest 未冻结 → 比较用 typed projection，不宣称正式 Conformance digest |
| 任务 §12 冻结制品零改动 / P3 发布门不绕过 | — | `static_surface::no_production_claims_and_publish_gate_untouched` 等 7 项 | **MODEL_VERIFIED** | — |

### 9.1 明确未达成的状态词

- `DURABLE_VERIFIED`：**零行**。仓库无已批准持久化引擎（§3.3 审计：仅 serde
  等序列化依赖，无 rocksdb/sqlite/sled/redb），持久化后端 BLOCKED；未以临时
  JSON wire format 冒充 Journal Protocol。
- `SCHEMA_FROZEN`：**零行**。Journal Event Envelope field-level AFIDL、22
  payload AFIDL、SemanticExecutionState AFIDL、AppendTurn/TurnCommitDigest、
  Command/Outbox、Checkpoint、Writer/Lease/Fence schema 全部未冻结（P4 §12
  缺口原样）；本模型全部 INTERNAL/NON-WIRE。
- `PRODUCTION_READY`：**零行**。Production Reducer、正式 Writer Authority、
  冻结 schema 均未具备。

---

## 10. TaskInvocation / Attempt / Worker Protocol / Started Barrier（P6 追踪，2026-10-25）

> 依据：任务 §4–§14；v6 §11、§22.9–§22.10、§24.9、§24.12–§24.13、§24.15。
> 实现载体：新 crate `crates/af-worker-protocol`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED 内部协议模型；FakeWorker/FakeScheduler/FakeEffectAdapter，
> 可观测执行计数器，无外部 I/O）。P5 侧本轮唯一适配：
> `SimulatedHandler` 的 Start/Cancel target 键归一化（`/cancel` 后缀剥离，
> v6 §24.10/§24.11 的 target 语义），af-durability 70 测试无回归。

| source_rule | code_symbol | test | status | blocker |
|---|---|---|---|---|
| 任务 §4.1 身份与基数（Invocation/Attempt 分离；ordinal 连续；单一 non-terminal business attempt） | `AttemptController::attempt_id`、`accept_schedule` 幂等恢复 | `conformance::attempt_ordinals_and_single_business_attempt` | **IMPLEMENTED（MODEL_VERIFIED）** | ID 字节派生未冻结（类型化内部标识） |
| v6 §24.9 语义相位 vs 物理状态分离 | P4 `InvocationPhase/AttemptPhase`（冻结）+ P6 `TicketState/LeaseState`（物理侧） | `conformance::attempt_ordinals_and_single_business_attempt`、`cancellation_outcome::command_ack_triggers_neither_started_nor_terminal` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| 任务 §4.3 六类身份隔离（P1 五类分类） | `identity::InvocationId/AttemptId/WorkerId→RuntimeOccurrence`；`LeaseId/StartPermitId→AuthorityLease`；Generation=P5 newtype | `conformance::identity_families_are_distinct_typed_categories`、`identity_category_impls_compile` | **IMPLEMENTED（MODEL_VERIFIED）** | 同上 |
| 任务 §5.1 Ticket 只来自已提交 Outbox 命令 + 三值 ACK | `SchedulingTicket::from_accepted_command`、`AttemptController::accept_schedule`（要求 `CommandPayload::ScheduleTaskAttempt`） | `replacement_recovery::controller_requires_ticket_from_committed_outbox`、e2e 链路 | **IMPLEMENTED（MODEL_VERIFIED）** | durable acceptance 为模拟语义（P5 后端 BLOCKED） |
| 任务 §5.2 AttemptController：代际唯一分配方；五种 generation 不共用计数器 | `AttemptController::allocate_generation`（每 Attempt 单调不复用）；复用 `af_durability::AttemptExecutionGeneration` | `conformance::identity_families_are_distinct_typed_categories`、`started_barrier::permit_binding_and_single_use` | **IMPLEMENTED（MODEL_VERIFIED）** | Lease/Fence wire 未冻结 |
| 任务 §5.3 FakeScheduler 受控 Placement | `FakeScheduler::place`（round-robin 确定性；资源不可用/预算注入） | `replacement_recovery::pre_start_worker_lost_replaces_same_attempt`、e2e | **IMPLEMENTED（MODEL_VERIFIED）** | 非 production Scheduler |
| 任务 §6 AttemptEnvelope 概念绑定全集（内部类型化） | `envelope::AttemptEnvelope`（12 类字段 + lease + WorkerView） | `started_barrier::invalid_envelope_or_lease_or_contract_cannot_start` | **IMPLEMENTED（MODEL_VERIFIED）** | field-level AFIDL 未冻结；authority/resource 为 TEST 标记，非生产授权 |
| 任务 §6.1 Prepare Gate 八项校验 | `envelope::prepare_validate`（按序 8 检查） | 同上（8 项全跑断言）+ `pre_start_worker_lost_replaces_same_attempt`（stale envelope 拒绝） | **IMPLEMENTED（MODEL_VERIFIED）** | 测试授权≠EffectGrant（显式标注） |
| **任务 §7 Worker Started Barrier（最高优先级）** | `barrier::PermitIssuer::issue`（canonical fact 查询 + processed 校验 + fence/lease 校验）→ `StartPermit`（绑定 run/epoch/invocation/attempt/gen/started_fact/lease） | `started_barrier::full_barrier_chain_candidate_fact_permit_execution`、`candidate_without_canonical_acceptance_cannot_start`、`permit_binding_and_single_use`、`execution_entry_requires_permit_handle` | **IMPLEMENTED（MODEL_VERIFIED）** | Permit wire schema 未冻结（内部受限类型）；TaskAttemptStarted payload schema 未物化 |
| 任务 §7.1 非 Started-Fact 清单（candidate/入队/ACK/lease/mid-write 均不算） | `canonical_started_fact`（仅 committed+processed 事实） | `started_barrier::candidate_without_canonical_acceptance_cannot_start`（#4–#6） | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §7.3 Started 竞争（Cancel/重复/stale gen） | gate dedupe + issuer 拒绝链 | `started_barrier::permit_binding_and_single_use`、`cancellation_outcome::cancel_before_start_tombstone_blocks_late_start` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §7.4 执行入口强制门 + 可观测计数器 | `FakeWorker::begin_effect_capable_execution`（唯一入口，typed handle）+ `execution_counter` | 全部 5 个 started_barrier 测试（counter==0 断言） | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §8.1 Pre-start Re-placement（同 AttemptId 新 Generation，无新 ordinal） | `AttemptController::pre_start_replacement`（canonical 查询前置） | `replacement_recovery::pre_start_worker_lost_replaces_same_attempt` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §8.2 Post-start Lost（不透明重跑；Recovery 未关闭禁新 Attempt） | `post_start_lost_fence`；P4 recovery_pending_attempt 语义 | `replacement_recovery::{post_start_lost_forbids_same_attempt_rerun,recovery_open_blocks_new_attempt}` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | Retry 归属 Runtime（P4 决策），Worker/Scheduler 无权 |
| 任务 §8.3 Crash-gap 四态；UNKNOWN ≠ NOT_APPLIED | `FakeEffectAdapter`（StillUnknown 注入）+ recovery-close 安全阻断 | `replacement_recovery::unknown_effect_blocks_blind_retry`、e2e 失败链 | **IMPLEMENTED（MODEL_VERIFIED）** | Provider Reconciliation 协议缺失 → 阻断保留 |
| 任务 §9 Cancel/Tombstone（before/after/race 七场景） | P5 `SimulatedHandler`（target 归一化）+ `FakeWorker::notice_cancel`（cooperative）+ prepare 拒绝 | `cancellation_outcome::{cancel_before_start_tombstone_blocks_late_start,cancel_after_start_is_cooperative_not_terminal}` | **IMPLEMENTED（MODEL_VERIFIED）** | 精确 timeout 策略未冻结（只验证安全不变量） |
| 任务 §10 Terminal Outcome（幂等/冲突/stale 三路分离） | `outcome::OutcomeLedger::submit`（digest 比较 + 代际校验） | `cancellation_outcome::outcome_idempotent_conflict_stale` | **IMPLEMENTED（MODEL_VERIFIED）** | Outcome digest 为内部表示；Result durability 为 staged 模型 |
| 任务 §11 Effect/Usage Evidence 分离 + Late 隔离 | `evidence::{EvidenceQuarantine,validate}`（accept-late / quarantine，不销毁不覆盖） | `cancellation_outcome::late_evidence_not_silently_lost` | **IMPLEMENTED（MODEL_VERIFIED）** | Evidence Store / EffectReceipt AFIDL 缺失（不宣称正式审计链） |
| 任务 §11.2 FakeEffectAdapter（计数/注入/崩溃位/独立 Receipt/无 I/O） | `evidence::FakeEffectAdapter` + `ProviderDispatchRecord`（§24.13 dispatch-before-call 形态） | e2e 失败链、`static_surface::no_io_or_external_access` | **IMPLEMENTED（MODEL_VERIFIED）** | 不签发真实 EffectGrant/CredentialLease |
| 任务 §12 三通道分离（Control/Progress/Data 不入 Journal） | `evidence::WorkerChannel` 三型 + 行为断言 | `conformance::progress_channels_never_become_facts`、`cancellation_outcome::command_ack_triggers_neither_started_nor_terminal` | **IMPLEMENTED（MODEL_VERIFIED）** | 内存通道；非生产 gRPC/HTTP |
| 任务 §13 端到端链路（16 步） | tests/common Harness + `e2e_chain` | `e2e_chain::end_to_end_success_chain_a_then_b`（A+B→Succeeded + replay 等价） | **IMPLEMENTED（REFERENCE_INTEGRATED）** | 依赖 P5 内部模型（非生产） |
| 任务 §13 失败链路（Lost/UNKNOWN 不重执行） | 同上 | `e2e_chain::end_to_end_failure_chain_lost_worker_unknown_effect` | **IMPLEMENTED（MODEL_VERIFIED）** | 同上 |
| 任务 §14.1–§14.4 三十二项最低覆盖 | 6 个测试文件 32 项 | `cargo test -p af-worker-protocol`（32/32） | **IMPLEMENTED（MODEL_VERIFIED）** | 竞争用确定性 staged/CAS，无 sleep |

### 10.1 明确未达成的状态词

- `DURABLE_VERIFIED`：**零行**（P5 真实持久化后端缺失；durable acceptance 为模拟语义）。
- `SCHEMA_FROZEN`：**零行**（Worker Protocol / Envelope / Permit / Lease /
  EffectReceipt / UsageReceipt 的 field-level AFIDL 全部未冻结）。
- `PRODUCTION_VERIFIED`：**零行**（无 Production Worker Service、无真实
  Effect、无 Authority Broker）。
- P3 `PlanCore::publishable()` 阻断原样；P2 draft_blocked golden 原样。

## 11. Durable Interaction：Await/Signal · Timer · ChildExecution（P7 追踪，2026-10-25）

> 依据：任务 §1–§18；v6 §4.4、§22.4、§22.6、§22.7、§24.7–§24.11、§24.18–§24.22；SPEC §3.5、附录 A §25。
> 实现载体：新 crate `crates/af-interaction-runtime`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED；FakeAuthenticator/FakeSignalValidator/SignalIngress、
> MailboxView、FakeTimerService（显式 VirtualTime）、FakeChildRuntime + ownership
> registry、共享 OutboxDriver、interaction invariants；无 I/O、无 wall clock、无
> serde、无新 digest domain）。服务层只生产 candidate，journal 写入全部走 P5 gate。
>
> P4/P5 最小修正（已在表中标注，全部为非冻结机器字段层修正，13 opcode / 22 event /
> 11 command / 5 decision 词汇零变更）：
> 1. `SimulatedHandler` child pair 归一化补 `/child` 后缀（Start slot `"op1:"` 与
>    Cancel slot `"op1:/child/cancel"` 现指向同一 target，tombstone 才能链接）；
> 2. P5 admission 补 run_id/execution_epoch 强校验（`RunIdentityMismatch/EpochMismatch`
>    变体 P5 已定义但 admit 路径未执行）——cross-run correlation isolation 硬边界；
> 3. P4 `CancelTimer` 的 CommandSlotKey 改为 `{timer_slot}/cancel`（payload
>    `timer_slot` 不变），消除 Schedule/Cancel 同 slot 导致的 CommandId 碰撞
>    （CommandSlotKey 取值构造规范明确未冻结）；
> 4. P4 timer-win 的 loser cancellation 不再丢弃命令（`apply_event` 贯通 commands）；
> 5. P4 `CancelRequested` attempt 现可接收 canonical terminal outcome
>    （cooperative cancellation closure，v6 §22.4；stale-generation 拒绝仍在 P6 协议门）。
> 附带 clippy 1.96 卫生：af-flow/af-contract/af-portable 6 处 `sort_by_key`/`is_ok_and`
> 等价改写（无语义变化，相关 crate 测试全过）。

| source_rule | code_symbol | test | status | blocker |
|---|---|---|---|---|
| v6 §4.4 ExternalEvent/Signal/Trigger/Await/Timer/JournalEvent 严格区分；Signal=发往已有 Run 的 typed durable message | `signal::SignalEnvelope`（run/epoch/interaction/correlation/type/target/payload_ref）；仅生产 `EventPayload::SignalAccepted` candidate | `signal_await::untrusted_or_misrouted_signals_rejected`、static_surface | **IMPLEMENTED（MODEL_VERIFIED）** | SignalEnvelope/SignalAccepted payload AFIDL 缺失；Trigger(新 Run)不在 P7 |
| v6 §4.4 stable target/correlation，business key 不足；interaction_id | `identity::{InteractionId,CorrelationHandle}`（RuntimeOccurrence 分类）；`SignalIngress::ingest` 空 correlation/空 target fail-closed | `untrusted_or_misrouted_signals_rejected`、`every_child_has_exactly_one_parent_no_detach`（category witness） | **IMPLEMENTED（MODEL_VERIFIED）** | CorrelationHandle/InteractionId 机器编码未冻结（推荐强度 SHOULD 层语义） |
| 任务 §5.2 ingress 管线 Auth(Fake)→Validate→Normalize→Candidate | `FakeAuthenticator`、`FakeSignalValidator`（均显式 TEST 标记）、`SignalIngress`（只读 store，无写路径） | `untrusted_or_misrouted_signals_rejected`（unauth/unknown run/epoch/type/target/schema 六分支） | **IMPLEMENTED（MODEL_VERIFIED）** | 生产 PolicyDecision/订阅规则 BLOCKED；测试授权非生产授权 |
| 任务 §5.3 信任边界（run/epoch/type/schema/terminal gate） | `SignalIngress::ingest`（7 类 `IngressRejection`）+ P5 admission run/epoch 强校验（新增） | 同上；`child_lifecycle::cross_run_child_identity_isolated`（RunIdentityMismatch） | **IMPLEMENTED（MODEL_VERIFIED）** | cross-epoch mailbox 保留规则无逐字规范（安全策略=拒绝并报告缺口） |
| v6 §24.9 WaitState 出现即 ARMED；无 CREATED 相位 | 复用 P4 `AwaitState{armed}`；`await_transition` | `signal_await::late_signal_wakes_armed_wait`、`wait_ack_is_not_a_match` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | pending-wait 记录 AFIDL 缺失 |
| 任务 §4.1 Await 被动 durable suspension，不占 Worker/Lease | crate src 静态无 `af_worker_protocol/AttemptController/StartPermit/Lease` | `static_surface::await_never_touches_worker_surface`、`await_has_no_implicit_timeout` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| v6 §24.9/§22.7 early-signal mailbox 按 JournalSeq 排序；进入即消费不发 ArmWait | P4 `ReferenceSemanticState::mailbox` + reducer；P7 `MailboxView::{pending,first_match,is_canonically_ordered}` | `signal_await::early_signal_consumed_without_armwait`、`mailbox_consumes_in_journal_seq_order`、`e2e_chains::chain_1_early_signal_await` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | per-Run mailbox record AFIDL 缺失 |
| v6 §4.4/§22.7 single-consumer Signal 至多消费一次 | P4 reducer `consumed` 单次翻转 + P4 invariant `signal_consumed_at_most_once` + P7 `mailbox_event_key_unique` | `duplicate_signal_consumed_once`、`same_correlation_two_signals_first_journal_seq_wins`、`recovery_does_not_reconsume_signal` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | SignalConsumptionRecord 无独立对象（消费为派生状态） |
| 任务 §6.3/§13 CancelWait 不删除 Signal | CancelWait 只动 handler target（tombstone）；mailbox 纯函数不受影响 | `signal_await::cancel_wait_keeps_signal_and_tombstones_target` | **IMPLEMENTED（MODEL_VERIFIED）** | cancel 后再匹配/保留期策略未冻结（不自创行为；信号保留为安全状态） |
| v6 §24.21 AWAIT 无隐式 timeout | 无 ScheduleTimer 与 await 关联；VirtualTime 推进不产生事实 | `await_has_no_implicit_timeout` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| Mailbox/挂起 wait 可仅由 canonical Journal 重建 | `mailbox::reconstruct_mailbox_from_journal`（committed+processed 扫描）+ `reconstruction_matches_state`；P7 invariant `check_all` 每链路执行 | 所有 E2E 链路；`recovery_consistency::replay_equals_checkpoint_tail` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §7.1/§7.2 Timer 相位 active/fired/closed；Reducer emit ScheduleTimer 即 active；ACK 非事实 | `timer::FakeTimerService`（`TimerPhase`/register/cancel/advance）+ sync 自 P5 ACK | `timer_virtual::schedule_ack_is_not_fired`、`cancel_timer_ack_while_active_is_not_a_fact` | **IMPLEMENTED（MODEL_VERIFIED）** | TimerState/TimerId 机器 schema 缺失；active 相位时机以 P4 reducer emit 为准 |
| 任务 §7.2 显式 VirtualTime（无 wall clock/sleep/thread） | `timer::VirtualTime(pub u64)`；due 排序 `(deadline, slot)`；src 无 SystemTime/Instant/sleep | `virtual_time_is_deterministic`、`static_surface::no_io_or_wall_clock`、`competition_does_not_depend_on_wall_clock` | **IMPLEMENTED（MODEL_VERIFIED）** | 仅 reference/conformance 虚拟化要求 |
| 任务 §7.3/§7.4 TimerFired 只经 Candidate→Gate；closed/canceled/late 由 gate+current state 决定 | `FakeTimerService::advance/fire_candidate_for`（纯 candidate）；P4 reducer late-fire inert | `timer_fired_only_through_gate`、`duplicate_timer_fired_no_double_trigger`、`late_timer_fired_is_inert_after_child_terminal` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | TimerFired payload schema 缺失 |
| v6 §24.11 timer Start/Cancel tombstone（cancel-before-schedule） | 复用 P5 `SimulatedHandler` timer pair + `FakeTimerService::{cancel(Tombstone),register 拒绝}` + CancelTimer 独立 slot 修正 | `timer_virtual::cancel_before_schedule_tombstone` | **IMPLEMENTED（MODEL_VERIFIED）** | 真实 handler durable acceptance BLOCKED |
| v6 §4.4/§22.4/§24.8 Timer vs Child 竞争由 Journal monotonic seq 决定 | P4 reducer（active child→win/latch/completing；winner immutable）；P7 显式交错测试 | `journal_seq_decides_simultaneous_timer_and_child`、`competition_does_not_depend_on_wall_clock` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| v6 §22.4 ForwardOutcomeLatched ≠ LifecycleTerminal；timer 赢后 COMPLETING 等 child 收束 | P4 `LifecyclePhase::Completing` + timeout_transition(timer_won 等 child terminal)；P4 修正：loser cancel 命令不再丢弃 | `timer_virtual::timer_win_keeps_parent_completing_until_child_cleanup`、`e2e_chains::chain_2_timer_wins_timeout_child_closure` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| v6 §22.4 timer 赢取消 child（live attempt→CancelTaskAttempt；Cancelled outcome 走 canonical） | P4 修正 CancelRequested 可收 terminal outcome；P6 协议门校验 generation | chain_2（counter==1 无盲重试）、`invariants_hold_throughout_timeout_chain` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| 任务 §9 ChildExecution 相位 start_requested/started/cancel_requested/terminal | `child::FakeChildRuntime(ChildSidePhase)` + P4 `CallSubflowState/ChildPhase` | `child_lifecycle::start_ack_is_not_started`、`child_started_fact_advances_started`、`child_terminal_is_canonical` | **IMPLEMENTED（MODEL_VERIFIED）** | ChildExecution/ID 字段缺失；无 RunManifest/admission（模拟 child runtime） |
| v6 §24.9 Start ACK ≠ Started（仅 ChildStarted fact 进入 started） | `on_start_accepted`→StartRequested 侧态；`started_candidate`+owner gate→`mark_started` | `start_ack_is_not_started`、`e2e_chains::chain_3_call_subflow_lifecycle` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §9.5/§9.6 Parent/Child ownership：exactly one parent；terminal owner⇒no active child；v1 no detach | `FakeChildRuntime`（(run,child_run)→parent 唯一索引、`DetachedChildForbidden/AlreadyOwnedByOtherParent`、`active_owned_children`）；P7 invariant `terminal_owner_no_active_owned_child` | `every_child_has_exactly_one_parent_no_detach`、`parent_terminal_requires_child_closure` | **IMPLEMENTED（MODEL_VERIFIED）** | ChildRunBinding/ParentChildOwnership 机器记录缺失 |
| 任务 §9.6 Parent cancel 传播（cooperative；ACK≠terminal） | P4 sweep `CancelChildExecution` 命令 + `on_cancel_accepted(CancelRequested)` | `parent_cancel_propagates_to_child`、`cancel_ack_is_not_terminal` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| v6 §24.11 child cancel-before-start tombstone；late start 不复活 | P5 handler FSM（child target 归一化修正）+ runtime tombstone 拒绝 started candidate | `cancel_before_start_tombstone_blocks_late_start`、`e2e_chains::chain_4_failure_tombstone_stale_redelivery` | **IMPLEMENTED（MODEL_VERIFIED）** | 伪造 ChildStarted fact 的 wire 级强制缺失（模拟层安全边界；P4 reducer 仍按语义 fact 处理） |
| Child terminal 不可逆；重复幂等/冲突安全处理 | P4 reducer fail-closed + P5 EventKey Duplicate/Conflict | `child_terminal_irreversible`、`duplicate_terminal_idempotent_or_conflict` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| cross-run child/signal identity 不混淆 | registry (run,child_run) 双键；ingress + admission 双层 run/epoch 校验 | `cross_run_child_identity_isolated`、`untrusted_or_misrouted_signals_rejected` | **IMPLEMENTED（MODEL_VERIFIED）** | cross-epoch 规则缺口（见上） |
| 任务 §10 五类 Start/Cancel pair 统一机制（Attempt/Timer/Wait/Child/Obligation） | 全交互经 P5 `SimulatedHandler` + 共享 `dispatch::dispatch_pending/fail_and_redeliver`；无 bespoke dedupe | `command_redelivery_creates_no_new_fact`、`handler_crash_ack_is_never_outcome`、chain_4 | **IMPLEMENTED（MODEL_VERIFIED）** | Obligation pair 未做场景驱动（P5 已有 FSM 单测） |
| stale DispatchFence / writer takeover | P5 watermark + ownership；timer 侧 generation 校验 | `timer_virtual::stale_generation_rejected`、`recovery_consistency::writer_takeover_rejects_stale_fence`、chain_4 | **IMPLEMENTED（MODEL_VERIFIED）** | wire Fence 未冻结 |
| 任务 §13 interaction invariant 扩展 | `invariants::check_interaction_invariants`（mailbox 顺序/唯一、timer latch 一致、child 相位一致/closure）+ `check_all`（P4 11 项+P7+journal 重建） | `invariants_hold_throughout_timeout_chain`、`parent_terminal_requires_child_closure`（负向）、各 E2E | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §11/§12.D Replay/Recovery：full==checkpoint+tail==committed；不重复消费 | P5 recovery 复用；checkpoint 边界 | `replay_equals_checkpoint_tail`、`same_history_twice_is_identical`、三条成功链尾部等价断言 | **IMPLEMENTED（REFERENCE_INTEGRATED）** | 无真实持久化（MODEL 层） |
| 任务 §12.D unknown journal fail-closed | P5 corruption injection | `unknown_journal_event_fails_closed` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §11 三条成功 E2E + 一条安全失败链 | tests/common Harness（4 plan + P6 bridge） | `e2e_chains::chain_{1,2,3,4}` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| 任务 §14 边界（无新 opcode/event/command/decision/truth；无 HTTP/生产服务/detach） | static_surface 8 项（无 serde/IO/clock/digest domain/af-compiler/publishable/escape literals；service 模块无 journal 写路径） | `static_surface::*` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| 任务 §12.1–§12.4 40 个覆盖方向 | 6 测试二进制 52 测试（signal 11 / timer 10 / child 11 / e2e 4 / recovery 8 / static 8） | `cargo test -p af-interaction-runtime`（52/52） | **IMPLEMENTED（MODEL_VERIFIED）** | 确定性交错，无 sleep |

### 11.1 明确未达成的状态词

- `DURABLE_VERIFIED`：**零行**（无真实持久化后端；handler/timer/child 均为进程内模拟，
  `crash_reset` 只模拟易失表丢失；跨进程 durable interaction 未验证）。
- `SCHEMA_FROZEN`：**零行**（18 个审计对象中无任何 field-level runtime AFIDL；仅有静态
  plan 侧 `AwaitBody/TimeoutBody/CallSubflowBody` 在 `semantic-ir.afidl` 冻结；
  SignalAccepted/TimerFired/ChildStarted/ChildTerminal payload schema、mailbox record、
  correlation 匹配谓词、CommandSlotKey 取值、child admission linkage 全部缺失）。
- `PRODUCTION_VERIFIED`：**零行**（无 HTTP/webhook ingress、无生产 timer scheduler、
  无 child run service；authenticator/validator 为 TEST 标记）。
- 规范缺口（记录但不擅自补齐）：cross-epoch mailbox/wait 迁移规则；CancelWait 后信号
  再匹配/保留期；§22.5 `ChildStarted` 与 §24.5 `ChildExecutionStarted` 命名漂移
  （冻结 registry af-spec 采用 `ChildStarted/ChildTerminal`，实现以冻结 registry 为准）。
- P3 `PlanCore::publishable()` 阻断、P2 draft_blocked golden、Analysis8 staging、
  TODO-RETRIEVE-001..004、guardian/cgroup 缺失均原样保留。

## 12. Effect / Resource / Delegation / Policy / InfoFlow / Receipt / Budget（P8 追踪，2026-11-04）

> 依据：任务 §0–§22；v6 §3.3–3.6、§5.2–5.5、§8、§9、§11、§13.10、§22.10–22.14、
> §24.13–24.17、§24.20、§25.6；SPEC 附录 A §25.2。
> 实现载体：新 crate `crates/af-effect-runtime`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED；FakeProvider/FakePolicyEvaluator/FakeCredentialBroker/
> FakeReconciler，显式 LogicalInstant，无 I/O/wall clock/serde wire/新 digest domain）。
> 强制力来自**执行入口**而非枚举/配置：拒绝路径 FakeProvider call count==0；成功路径
> 经 grant consume + committed dispatch record 才执行一次。冻结静态层全部复用
> （af-effect 代数、af-resource、af-flow `check_flow`/catalog、af-usage、af-contract 13 字段）。

| source_rule | code_symbol | test | status | blocker |
|---|---|---|---|---|
| §3.4 Actual⊆Granted⊆Declared | `declared::DeclaredEnvelope`（frozen EffectSignature/`contains` 代数 + occurrence ledger + guard）、`grant::authorize` 八交集、`invariants::check_inclusion` 事后再推导 | `intent_declared::*`（10）、e2e chain A `check_inclusion` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | open/unknown row 不发 grant（保守，bounded-open 运行时行规则未冻结） |
| §22.10 Exact EffectIntent 绑定全集 | `intent::ExactEffectIntent`（run/epoch/scope/invocation/attempt/generation/op/logical resource/exact args/subject/purpose/provenance/labels/taints/idem/recovery）+ `digest_hex`（P5 internal_sha2，非冻结 IntentDigest） | `intent_declared::exact_intent_digest_changes_with_arguments`、`grant_invalidated_by_resource_rebind_and_generation_change` | **IMPLEMENTED（MODEL_VERIFIED）** | EffectIntentDigest 字节布局/domain MISSING（显式不宣称 ABI） |
| §24.13 参数 TOCTOU | Grant 绑定完整 intent digest；dispatch 门 `grant.intent_digest != intent.digest_hex()` 拒绝；generation 改变拒绝 | `adapter_gate::start_permit_alone_is_not_effect_authorization`、`credential_lease_bound_to_exact_intent_audience_and_ttl`（IntentRebound） | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §22.10 grant 八交集公式 | `grant::AuthorizationInputs`（declared/chain/scope/live/handle/infoflow/budget/fence）+ PDP + obligations，facet-tagged `GrantDenial` | e2e A/B/C；`authority_resource::*`、`policy_obligation::*` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 生产 PDP 为 FakePolicyEvaluator（无默认 allow） |
| grant 默认 single-intent | `EffectGrant{single_use:true, used}`、`consume()`、`fresh_copy` test seam | `adapter_gate::single_use_grant_cannot_be_consumed_twice`、invariants GrantReused | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §5.2/§24.13 ResourceHandle 绑定 | `resource::ResourceHandle`（logical identity/type/adapter/ceiling/run/epoch/scope/attempt/flow 约束/attenuation chain）；Handle≠Grant | `authority_resource` confused-deputy 8 例（run/attempt 错配、read vs write、scope 不覆盖、revoked/expired、adapter 错配、identity 错配） | **IMPLEMENTED（SECURITY_GATE_TESTED）** | ResourceBinding/Handle AFIDL 未冻结（内部表示） |
| §24.13 七链 ResourceType…PhysicalResource | 复用 af-resource RequirementRow + `ResourceBinding/LogicalResourceIdentity/ResourceHandle/CapabilityCeiling`（无 PhysicalResource） | 同上；`handle_attenuation_only_removes_capability`（attenuation chain） | **IMPLEMENTED（MODEL_VERIFIED）** | 无真实 adapter/物理资源 |
| §2.1 raw 资源不下发；opaque capability | FakeResourceAdapter 只发 scoped handle；`credential::OpaqueToken` 私有构造 + 仅 redacted Display；ArtifactRef 非 bearer | static_surface `opaque_token_is_not_a_workflow_value`、`no_real_credentials_or_production_services` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| §8.3/§22.14 权限衰减 A_task⊑…⊑A_delegator | `authority::{DelegationGrant,DelegationChain::effective_ceiling}`（链上交集、ceiling amplification/redelegation/cycle/depth/expiry/revoked/grantee/run/scope 全拒绝） | `authority_resource::*` delegation 9 例 | **IMPLEMENTED（SECURITY_GATE_TESTED）** | DelegationGrant AFIDL 未冻结 |
| §8.4 DelegationGrant 9 字段 | issuer/grantee/ceiling/purpose/run-scope binding/expiry/can_redelegate/max depth/parent；默认不可再委托 | `redelegation_default_forbidden`、`delegation_cycle_detected`、`delegation_depth_enforced` | **IMPLEMENTED（MODEL_VERIFIED）** | 正式 token encoding 未定义 |
| §7.3/§22.14 Live Safety 只收窄 | `LiveSafetyOverlay::apply_narrowing`（对 admitted + 前序有效 ceiling 单调收窄，op 撤销 sticky） | `live_safety_can_narrow_but_not_widen`（revoke→拒；revision2 不能加回） | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §8.6 PDP/PEP 分离；6 决策 | `policy::{PolicyDecision(Allow/Deny/RequireApproval/Reauth/StepUp/AllowWithConstraints), PolicyEvaluator trait, FakePolicyEvaluator}`；PEP=dispatch gate | `policy_obligation::deny_and_unavailable_are_distinct`、`reauth_and_step_up_kinds_surfaced`、`allow_with_constraints_*` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 无真实 Policy Engine |
| §24.20 Unavailable≠Denied | `SecurityFailure::{Denied,ObligationPending,ReauthRequired,PolicyUnavailable,ProtocolViolation}` 分离；无注入=fail-closed Deny | `deny_and_unavailable_are_distinct`、`no_injection_is_fail_closed_deny` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 五词安全失败词为任务 §8.2 口径（规范无逐字集合，已在报告记录） |
| §8.7/§22.14 Approval exact intent、不扩权 | `policy::{Obligation,ObligationEvidence,ObligationStore}`（PENDING/SATISFIED/DENIED/EXPIRED；evidence 绑 digest/approver/expiry/one-time；REQUIRE→evidence→reevaluate→grant） | `approval_obligation_flow_*`、`one_time_evidence_cannot_be_reused`、`parameter_change_invalidates_approval`、`approval_never_widens_authority` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | RuntimeObligation AFIDL 缺失（P3 template 仍未冻结） |
| §22.10 StartPermit 必要非充分 | `dispatch` 门顺序：fence→grant digest/consume→handle→credential→record→provider；无 grant 时 fence 有效仍零调用 | `adapter_gate::{invalid_fence_blocks_before_record,start_permit_alone_is_not_effect_authorization}`、e2e chain B | **IMPLEMENTED（SECURITY_GATE_TESTED）** | ExecutionFence 为 P6 测试桥接 trait seam |
| §24.13 ProviderDispatchRecord 先于 call | `dispatch::DispatchLog{staged,committed}`：stage→commit 后才 provider.call；staged 不可调用 | `full_gate_dispatches_once_*`、`dispatch_record_staged_but_uncommitted_cannot_call`、crash points | **IMPLEMENTED（MODEL_VERIFIED）** | 进程内事务，非真实 durable-before-call（P5 后端 BLOCKED） |
| §10.3 单 adapter 入口 + FakeProvider | `dispatch::dispatch` 是 src 中唯一 `.call(` 点（static 词法）；FakeProvider 计数/注入/lost/stale/idempotent dedup | static `provider_call_only_through_single_dispatch_gate`；`duplicate_dispatch_under_stable_key_executes_once`、`response_lost_is_unknown_not_not_applied` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 无真实 HTTP/DB/LLM |
| §11 Credential Broker | `credential::FakeCredentialBroker`（Grant→lease；audience/resource/op/attempt/intent digest 绑定、TTL、rotation、revoke；token 不导出） | `credential_lease_bound_*`、`credential_rotation_keeps_binding_without_baseline_change` | **IMPLEMENTED（MODEL_VERIFIED）** | CredentialLease AFIDL/Secret Store MISSING |
| §22.11/§24.14 ValueEnvelope + Provenance DAG | `lineage::{ProvenanceStore（content-addressed、acyclic）,ValueEnvelope,ProvenanceNode}`，11 种 LineageKind 边 | `information_flow::provenance_preserves_*`、`taint_union_*`、`provenance_unknown_parent_and_acyclicity` | **IMPLEMENTED（MODEL_VERIFIED）** | ValueEnvelope/ProvenanceRef AFIDL 未冻结；复用 `provenance` hash domain 名但非新 domain |
| §9.4 Taint 强 mixer / union | `ProvenanceStore::{derive_expression,model_output}`（model output ExternalData + model_generated taint + unknown）+ af-flow union | `model_output_is_strong_mixer_and_cannot_be_instruction` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | — |
| §9.3 Instruction Authority | 外部内容最高 ExternalData；endorsement 才能升；`validate_instruction_authority` DAG 检查 | `external_content_has_no_instruction_authority`、`sanitization_and_schema_validation_do_not_endorse` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §9.5 Egress / Influence 两流独立 | `infoflow::InfoFlowGate` 按 sink classification（Plain→DataEgress；DecisionCapable→DecisionInfluence）复用 frozen `check_flow` | `data_egress_requires_*declassification`、`decision_influence_requires_endorsement` | **IMPLEMENTED（REFERENCE_INTEGRATED）** | sink catalog 为测试装配 |
| §9.6 Declassification/Endorsement 受权+证据+新节点 | `privileged_transform`（受权 contract + evidence_ref 必填，普通 task 节点被 gate 拒绝；lineage 保留） | `authorized_declassification_*`、unauthorized 节点被 gate 拒、`authorized_endorsement_*_grants_no_capability` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 受权 contract registry 为测试 TrustedTransforms |
| §3.4/§11.6 Receipt≠Outcome；四态 | `receipt::{EffectReceipt,ReceiptLedger}`（APPLIED/NOT_APPLIED/PARTIAL/STILL_UNKNOWN；immutable；idempotent redelivery） | `receipt_recovery::{identical_redelivery_is_idempotent,receipt_state_four_values_distinct}` | **IMPLEMENTED（MODEL_VERIFIED）** | EffectReceipt AFIDL 缺失；沿用 P4/P6 四态 |
| §24.13 冲突证据只在 aggregate | 同 dispatch 异 state→QuarantineReason::ConflictingEvidence（无第五种 per-receipt 状态，不覆盖） | `conflicting_receipts_quarantined_not_overwritten` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | CONFLICTING_EVIDENCE reducer aggregate 未接 P4 journal |
| stale/late evidence 保留 | Quarantine（StaleGeneration/AttemptClosed，late=true）不删除不覆盖 outcome | `stale_generation_evidence_retained_as_late`、`receipt_after_terminal_outcome_quarantined_not_dropped` | **IMPLEMENTED（MODEL_VERIFIED）** | — |
| §22.10 Reconciliation 受控 Effect | `reconcile::{FakeReconciler(purpose=Reconciliation 校验),ReconciliationResolution（追加证据）}` + `retry_decision` 四态映射 | `reconciler_is_a_controlled_effect_not_a_background_probe`、`reconciliation_outcomes_drive_retry`、`still_unknown_reconciliation_keeps_blocking` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 无真实外部对账系统 |
| §6.5/§24.21 UNKNOWN 不盲 retry | `ReceiptLedger::has_unresolved_unknown`、`RetryDecision::BlockedStillUnknown`、crash capsule | `unresolved_unknown_blocks_retry`、e2e chain D、`worker_lost_is_not_effect_not_applied` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 不宣称 universal exactly-once |
| §13 crash matrix 18 点 | `crash::{CrashPoint(18),RecoveryCapsule,matrix()}`（committed/reality/allowed/forbidden/invariant 逐行） | `crash_matrix_has_18_points_and_no_gap_allows_blind_retry`、`recovery_capsule_decision_table` | **IMPLEMENTED（MODEL_VERIFIED）** | 编号 8 任务列表预留（与规范一致，无伪造点） |
| §3.6/§24.21 Compensation | `compensation::plan`（仅 APPLIED、逆 canonical 序、UNKNOWN/PARTIAL 先 reconcile、稳定 key）；purpose=COMPENSATION 新 intent；不修改旧 receipt/不退款 | `compensation_budget::compensation_*`（6 例） | **IMPLEMENTED（REFERENCE_INTEGRATED）** | 补偿 component contract 为测试映射；未驱动 P4 COMPENSATION_SCOPE journal |
| §24.17 Budget reserve→execute→settle | `budget::SemanticBudget`（有限 meter ceiling、held/settled/released、retry 同 digest 复用、forward/recovery 分账） | `compensation_budget` budget 6 例 | **IMPLEMENTED（MODEL_VERIFIED）** | Semantic Budget ledger AFIDL 缺失；Quota/Scheduler 明确不实现 |
| UNKNOWN held / NOT_APPLIED release / PARTIAL actual | `settle(Applied/PartiallyApplied/NotApplied/StillUnknown)` + usage evidence | `settle_follows_reality_unknown_keeps_held`、`applied_and_partial_settlement_record_usage_evidence`、e2e D release | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §24.20/§25.6 六/七 Authority Plane 归属 | 类型分层：grant/lease=Security Authority；dispatch/receipt=External Reality；budget/usage=Accounting；provenance=Data Lineage；本 crate 不碰 P5 journal（词法无 admit/commit/append） | static `no_journal_write_path_in_security_crate`、`no_af_compiler_dependency` | **IMPLEMENTED（MODEL_VERIFIED）** | Audit/Incident plane 无实现（无 Audit Recorder/Incident 类型） |
| §17 六组负例 | 8 测试文件 94 测试（intent 10/authority 16/policy 9/infoflow 11/adapter 10/receipt 11/comp-budget 12/e2e 4/static 10 + lib 1） | `cargo test -p af-effect-runtime`（94/94） | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 确定性交错，无 sleep/真实网络 |
| 任务 §14 边界（无新 opcode/event/command/decision/truth plane；无真实 effect/credential/security service） | 复用冻结词汇；无 serde wire（static 词法）；无 digest domain；无 P3 publishable；Fake* 全 TEST 标记 | static_surface 10 项 | **IMPLEMENTED（MODEL_VERIFIED）** | — |

### 12.1 明确未达成的状态词

- `SCHEMA_FROZEN`：**零行**。30 个审计对象中仅静态侧 EffectSignature/ResourceTypeRef/IR
  ResourceSlot/flow/usage/component-contract 为冻结 AFIDL；全部运行时对象
  （Intent/Grant/Receipt/Handle/Delegation/Policy/Obligation/Credential/Dispatch/
  ValueEnvelope/Provenance/BudgetReservation）无 field-level AFIDL。
- `DURABLE_VERIFIED`：**零行**（dispatch-record-before-call 为进程内事务模型；P5 真实
  后端缺失，FakeProvider/Broker/Reconciler 均内存态）。
- `PRODUCTION_VERIFIED`：**零行**（无真实 provider/HTTP/DB/LLM、无真实 credential/secret
  store、无生产 PEP/PDP；ExecutionFence/InfoFlowEnforcer 为 trait seam）。
- 规范缺口：EffectIntentDigest 字节布局与 digest domain、CommandSlotKey 之外的
  authorization slot 规则、5 词安全失败词集合（任务口径，非规范逐字）、
  CONFLICTING_EVIDENCE 与 P4 reducer aggregate 的接线、Audit/Incident plane 对象、
  bounded-open effect row 的运行时上界规则。
- P3 `PlanCore::publishable()`、P2 draft_blocked、Analysis8 staging、TODO-RETRIEVE-001..004、
  guardian/cgroup 缺失均原样保留。

## 13. Scheduler / Run Ownership / Execution Fencing / Distributed Coordination（P9 追踪，2026-11-05）

> 依据：任务 §0–§21；v6 §10、§22.8–22.9、§22.16–22.17、§24.5–24.6、§24.10–24.12、
> §24.17–24.19、§25.2–25.4、§25.6；SPEC 附录 A §25.2/§25.4。
> 实现载体：新 crate `crates/af-coordination-runtime`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED；单进程确定性分布式协调模拟，VirtualTick 虚拟时间，无网络/
> 线程/锁/sleep/真实存储）。**复用不复制**：Run 所有权/Writer Fence/CAS 全部走 P5
> `DurabilityStore`（stage_ownership_acquire/install_staged/StaleBase/StaleOwner），
> Attempt 代际/Lease 仍由 P6 AttemptController 独占分配，硬约束匹配复用冻结的
> `af-execution` `match_execution_requirements`，P8 安全平面只读引用（SemanticBudget
> 仅出现在 invariants 模块）。

| source_rule | code_symbol | test | status | blocker |
|---|---|---|---|---|
| v6 §24.12 ReadyWork 只来自 committed 调度命令 | `scheduler::ReadyWork.command_id_hex`（携带 outbox CommandId 溯源）；`Scheduler::submit` 不创建 Invocation | `scheduler_governance::ready_work_carries_command_traceability` | **IMPLEMENTED（MODEL_VERIFIED）** | ReadyWork AFIDL NORMATIVE only |
| §24.12 同 Ticket 幂等、重复不二次调度 | `AdmissionController::reserve` 按 ticket_key 复用 reservation；`Scheduler::submit` queue 去重 | `duplicate_submit_is_idempotent` | **IMPLEMENTED（MODEL_VERIFIED）** | 真实 durable ticket 仍 BLOCKED（P5 后端） |
| §10/§24.17 Quota≠Budget≠Usage | `governance::QuotaLedger`（跨 Run 平台治理）与 P8 `SemanticBudget`（Run 本地）类型分离，invariants 只读校验 | `quota_limit_enforced`、`quota_budget_separation`、static `scheduler_cannot_mutate_semantic_budget_or_grants` | **IMPLEMENTED（INVARIANT_VERIFIED）** | Quota AFIDL MISSING |
| §10 L1527 Priority 不可绕过 Quota/Trust/Residency | 受控 `Priority` 枚举（Bulk/Normal/High/Critical，无 max-int）；quota gate 在 priority 之前 | `priority_does_not_bypass_quota`、`governance_unknown_tenant_and_outage_fail_closed` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | 政策服务为 Fake（无注入=fail-closed Deny） |
| §10 Hierarchical Fair Queue（算法为内部选择） | `fairness::HierarchicalFairQueue`（tenant 轮询游标→priority desc→sequence asc，确定性） | `fairness_round_robins_across_tenants` | **IMPLEMENTED（MODEL_VERIFIED）**；**无 starvation SLA 保证**（规范无界，报告记录假设） | HFQ AFIDL MISSING；不宣称冻结 ABI |
| §22.16 Governance 不可用不默认超限 | `EligibilityPolicy{available}` outage → GovernanceUnavailable；未知 tenant → UnknownTenant | `governance_unknown_tenant_and_outage_fail_closed` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §10/§24.17 Operational Condition≠Workflow Failure | `SchedulingCondition::{NoMatchingWorker,WaitingCapacity,HardRejected,WaitingQuota,GovernanceUnavailable}`，不生成 Retry/Outcome | `no_matching_worker_is_operational_condition`、`chain_b_operational_blocks_do_not_fail_workflow` | **IMPLEMENTED（MODEL_VERIFIED）** | 条件错误编码未冻结（内部模型） |
| §10 Hard vs Soft 约束分离 | `placement::PlacementMatcher`（hard=frozen af-execution 证明；soft=warm/locality/load/cost 仅排序） | `soft_preference_does_not_break_hard_constraint`、`hard_constraint_region_mismatch_rejects_placement` 等 12 例 | **IMPLEMENTED（REFERENCE_INTEGRATED）** | WorkerCapability 运行时 AFIDL MISSING（静态 ExecutionRequirements 冻结） |
| §10 确定性 tie-breaker（不进语义身份） | 排序 `(soft score desc, region, worker id)`，同输入同决策；placement id 不参与语义 | `scheduler_decisions_are_deterministic`、`deterministic_tie_break_on_equal_scores`、`physical_placement_does_not_change_semantic_decision` | **IMPLEMENTED（MODEL_VERIFIED）** | tie-breaker 显式内部实现 |
| §22.16 Atomic Admission Reservation 不超卖 | `admission::AdmissionController`（slots 上限、单 ticket 单 placement、Held/Confirmed/Released 生命周期） | `capacity_no_overcommit`、`waiting_capacity_recovers_without_new_ticket`、`cancel_releases_reservation_and_queue_position` | **IMPLEMENTED（MODEL_VERIFIED）** | AdmissionPermit AFIDL MISSING |
| §24.12 AttemptController 独占 ExecutionGeneration | P9 不分配代际（static surface 词法禁止重声明），调度产出仅交给 P6 控制器 | static `frozen_generation_newtypes_reused_not_redeclared`、`no_duplicate_ownership_or_attempt_controller` | **IMPLEMENTED（INVARIANT_VERIFIED）** | — |
| §24.18 单 Run 单 Canonical Writer | 复用 P5 `stage_ownership_acquire`+CAS（StaleBase）；`OwnershipCoordinator::acquire` 线性化 | `single_writer_per_run_cas`、`competing_acquires_linearize_by_cas` | **IMPLEMENTED（INVARIANT_VERIFIED）** | 单进程 CAS；分布式强一致 lease BLOCKED |
| §24.18 OwnerGeneration 单调不复用 | P5 `RunOwnershipRecord::acquire`（+1 严格单调）；`OwnershipHistory::verify_takeover` | `owner_generation_monotonic_no_reuse` | **IMPLEMENTED（INVARIANT_VERIFIED）** | — |
| §24.18 线性化情形 A/B，禁止第三结果 | A：takeover 前事实可见（RunStarted seq 不变）；B：旧 fence admit → StaleOwner；无第三历史 | `old_commit_before_takeover_visible`、`old_commit_after_takeover_rejected_stale_owner` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §24.18/§24.7 lease≠writer authority；checkpoint 排除 | `RunOwnershipLease`（临时协调 authority，内部模型）与 `JournalWriterFence`（最终写权威）分离；coordination 状态不进 checkpoint（P5 static 已禁） | `ownership_lease_expiry`、static `no_journal_write_path` | **IMPLEMENTED（MODEL_VERIFIED）** | RunOwnershipLease wire schema MISSING |
| §24.18 Failover 非 Journal Event、不改 Epoch/CommandId | takeover 前后 `run().epoch`/journal len/`CommandId::derive` 不变 | `failover_changes_only_owner_generation`、`failover_does_not_touch_command_identity` | **IMPLEMENTED（INVARIANT_VERIFIED）** | — |
| §24.18 Dormant Run 可释放/唤醒 | `OwnershipCoordinator::release(terminal=false)` 标记 dormant；wakeup 新代际 acquire，语义指针不变 | `dormant_run_release_and_wakeup` | **IMPLEMENTED（MODEL_VERIFIED）** | Dormant 状态 ABI 未冻结 |
| §24.18 新 Owner 从权威存储恢复，不信旧内存 | coordinator 仅持有 lease/head 侧态；语义真值只读 P5 store | `new_owner_uses_authoritative_store`、`coordinator_holds_no_semantic_state` | **IMPLEMENTED（INVARIANT_VERIFIED）** | — |
| §24.11 Dispatcher 四态（stale/duplicate/conflict/redelivery） | `dispatcher::DispatcherCoordinator`（watermark + payload digest + delivery id） | `stale_fence_first_acceptance_rejected`、`duplicate_delivery_after_acceptance`、`same_command_different_payload_conflicts`、`failover_redelivery_new_fence_same_command` | **IMPLEMENTED（MODEL_VERIFIED）** | CommandDispatchFence 无 Rust struct（仅 generation newtype） |
| §24.11 CommandId failover 不变；DeliveryId 多对一 | failover_redeliver 新 DeliveryId/新 fence，同一 CommandId 不重执行 | `failover_redelivery_new_fence_same_command`、`ack_lost_redelivery_is_safe` | **IMPLEMENTED（MODEL_VERIFIED）** | 跨进程 durable acceptance BLOCKED |
| §24.18/§22.5 Regional Ingress：Candidate 不直写 Journal | `region::RegionalIngress`（pending/routed/failed，EventKey 去重，run/epoch 校验，canonical 按 ingress seq） | `ingress_rejects_cross_run_and_epoch`、`duplicate_routing_dedupes_by_event_key`、`canonical_ordering_by_sequence`、`routing_failure_never_accepts` | **IMPLEMENTED（MODEL_VERIFIED）** | 跨 Region durable ingress BLOCKED（进程内 PendingFact） |
| §24.18 无 Owner 时 Candidate 可暂存 | `RegionalIngress` 不依赖 owner；route(None)→RoutingFailed 但保留 pending | `pending_ingress_without_owner` | **IMPLEMENTED（MODEL_VERIFIED）** | 进程崩溃后消息保留 BLOCKED |
| §22.16/§3650 RPO>0 副本不得自动接管 | `partition::FaultInjection::takeover_allowed`（confirmed_head < canonical → RpoLagging）；`OwnershipCoordinator::ensure_caught_up` | `lagging_replica_cannot_takeover`、`lagging_replica_takeover_blocked` | **IMPLEMENTED（SECURITY_GATE_TESTED）**；**不宣称 RPO=0** | 无真实复制存储/自动故障切换 |
| §24.18 Split-brain Fail Closed | `exactly_one_writer` 断言；不可验证 fence→ProgressDelayed（非第二历史） | `split_brain_exactly_one_writer`、`unverifiable_fence_fails_closed`、`chain_d_split_brain_safety` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §13.1 确定性故障注入（无 sleep/真实网络） | `partition::Fault` 9 类（隔离/ACK 丢失/重复/重排/lease 过期/stale generation/commit response lost），VirtualTick 驱动 | partition_rpo 12 例 | **IMPLEMENTED（MODEL_VERIFIED）** | 真实网络中断未模拟 |
| §24.17 Failover 不自动重放 UNKNOWN Effect | takeover 不创建 outbox command（entries 不变）；P8 RetryDecision 仍 BlockedStillUnknown | `failover_does_not_replay_unknown_effect`、`chain_e_failover_with_unknown_effect` | **IMPLEMENTED（SECURITY_GATE_TESTED）** | — |
| §3650 Failover 不迁移 Credential/Resource，权限不放大 | coordination crate 无 grant/credential 类型（static 词法）；placement 只产 capacity reservation | static `scheduler_never_owns_security_envelope`、`placement_does_not_touch_grants`、`region_excluded_from_semantic_identity` | **IMPLEMENTED（INVARIANT_VERIFIED）** | failover 后 P8 重新物化仅 Fake 测试 |
| §25.6 Coordination Authority 平面归属 | 新对象全部侧态（lease/ticket/quota/reservation/ingress），无 journal fact、无 semantic state 字段、无 serde wire | static `no_wire_serde_in_runtime_security_types`、`no_journal_write_path`、`deterministic_no_thread_races` | **IMPLEMENTED（MODEL_VERIFIED）** | Audit/Incident plane 仍 MISSING |
| Local-vs-Distributed 等价（v6 §22.17） | 同 ReadyWork→Lease→Attempt→Outcome 顺序；region 仅改 lease.region，语义三元组（generation/epoch/journal len）不变 | `local_distributed_equivalent_ordering` | **IMPLEMENTED（MODEL_VERIFIED）** | 仅单进程等价；DISTRIBUTED_VERIFIED 不可宣称 |

### 13.1 明确未达成的状态词

- `DISTRIBUTED_VERIFIED` / `DURABLE_VERIFIED` / `PRODUCTION_VERIFIED`：**零行**。全部为单进程内存模拟
  （MODEL_VERIFIED / INVARIANT_VERIFIED / SECURITY_GATE_TESTED）；无真实多 Region 服务、
  无强一致 lease、无复制存储、无 RPO=0、无跨进程崩溃恢复。
- `SCHEMA_FROZEN`：仅复用的静态 ExecutionRequirements/RegionRef/af-execution universes 为冻结
  AFIDL；P9 新对象（ReadyWork/Quota/FairQueue/CapacityReservation/RunOwnershipLease/
  RegionalIngress/RpoState 等）全部无 field-level AFIDL（25 对象审计：1.5 冻结、9 内部模型、
  其余 normative/missing）。
- 规范缺口：fairness starvation 界、cancel 释放 capacity 的显式规则（本轮内部实现选择）、
  scheduler tie-breaker、CommandDispatchFence/RunOwnershipLease wire、Audit/Incident 对象、
  生产 Scheduler/Quota 服务。
- P2 C-4、P3 publishable、Analysis8 staging、TODO-RETRIEVE-001..004、guardian/cgroup 全部原样保留。

## 14. Runtime Machine Contract Closure / Release Readiness（P10 追踪，2026-11-05）

> 依据：P10 任务 §0–§15；v6 §22.2–22.10、§22.21、§24.1–24.25、§25.2、§25.6、§25.8；
> SPEC §3、§9、附录 A。
> 实现载体：扩展既有 `af-spec`（不新建第二套注册系统）：`runtime_contracts.rs`
> （52 合同 M1–M5 清单 + 封闭词汇绑定 + 6 不变量链 + 冲突/Oracle/E2E 登记）、
> `runtime_validation.rs`（25 个 RCV 检查、repo 上下文加载、代码/测试证据面）、
> `runtime_readiness.rs`（fail-closed 成熟度评估、P3 发布门词法守卫、JSON 投影）；
> spec-check 新增 `runtime-contracts` / `runtime-contracts export` 子命令。
> 制品：`runtime-machine-closure-register.{md,json}`、`runtime-spec-registration-impact.md`。
> **INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED**：不分配 SpecificationId/RuleId/ABI/
> digest domain，不修改 `spec/registry/**`、rule-areas、staging、golden。
> 行格式保持 `source → machine_artifact → code → test → status → blocker`。

| source | machine_artifact | code | test | status | blocker |
|---|---|---|---|---|---|
| v6 §24.2–24.4 Run/Plan 合同（M1，9 项） | closure register M1-*（JSON 投影 15 字段/合同） | `runtime_contracts::CONTRACT_INVENTORY` | runtime_contracts.rs（inventory_shape/p3 gate 等） | **CLOSURE_REGISTERED**；SOURCE_VERIFIED×2、RELEASE_BLOCKED×1（MISSING）、DRAFT×6 | Plan/RunManifest/版本 AFIDL 未物化；P3 publishable 三 blocker 原样 |
| v6 §22.5 JournalEventEnvelope（P11 §6 审计：**15 字段**，纠正 P10“14 字段”文档缺陷） | M2-JOURNAL-ENVELOPE（INTERNAL_MODEL，draft@1） | `af_durability::JournalEventEnvelope` | journal_gate/crash_matrix + RCV 校验 + P11 DCV envelope 审计 | **INVENTORIED / NOT_WIRE** | envelope AFIDL、field_no、HashV1 迁移缺失 |
| v6 §24.5 22 类 Journal Event | M2-EVENT-PAYLOADS + VOCABULARY_BINDINGS（与 `JOURNAL_EVENT_FAMILY` 逐元素相等） | `af_reference_interpreter::EventPayload`、`af_spec::opcodes` | opcode_sheets（22）、`frozen_vocabulary_bindings_have_no_drift`、`vocabulary_drift_is_detected` | **STATIC_VERIFIED（名称封闭）/ GOLDEN DRAFT_BLOCKED** | payload 字段 schema 缺失；NAMING-1 映射显式登记 |
| v6 §22.7/§24.7 SemanticExecutionState | M3-SEMANTIC-STATE 等 12 项 | `af_reference_interpreter::ReferenceSemanticState`（REFERENCE_ONLY） | reference_semantics/invariant_groups | **REFERENCE_EXECUTABLE** | 状态 AFIDL 缺失；参考实现非机器权威 |
| v6 §24.19 StateDigest | M3-STATE-DIGEST（INTERNAL_SHA256_ONLY，domain 登记未用） | `af_durability::SemanticStateProjection` | checkpoint_recovery + RCV-010 负例 | **BLOCKED（无正式 StateDigest）** | canonical state bytes 未冻结 |
| v6 §24.6 AppendTurn 五元组原子性 | M4-APPEND-TURN 等 12 项 | `af_durability::{TurnProposal,CommittedTurn,DurabilityStore}` | append_turn（11）、crash_matrix | **INVARIANT_VERIFIED（进程内）** | 持久事务/wire envelope 缺失（需 durable 后端） |
| v6 §24.6 TurnCommitDigest | M4-TURN-COMMIT-DIGEST（INTERNAL_SHA256_ONLY） | `af_durability::TurnCommitDigest` | append_turn | **INVENTORIED / NOT_WIRE** | 无 HashV1 domain、无 canonical oracle |
| v6 §22.6/§24.10 11 Runtime Command envelope | M4-COMMAND-ENVELOPE（draft@1，封闭 11 名） | `af_reference_interpreter::CommandPayload`、`af_durability::OutboxState` | outbox_tests、opcode_sheets、RCV-008 | **STATIC_VERIFIED（名称封闭）/ GOLDEN DRAFT_BLOCKED** | 十字段 envelope AFIDL 与 golden 向量缺失 |
| v6 §22.6 Outbox/Delivery（多对一） | M4-OUTBOX-ENTRY/M4-DELIVERY/M4-HANDLER | `af_durability::{OutboxEntry,DeliveryId,SimulatedHandler}` | outbox_tests/cancellation_outcome | **INVARIANT_VERIFIED** | durable outbox/handler 协议缺失 |
| v6 §24.11–24.12 Handler/Started Barrier | M4-HANDLER、M5-ATTEMPT-LEASE | `af_worker_protocol::{StartPermit,AttemptExecutionLease}` | started_barrier（5）、IC-3 链校验 | **INVARIANT_VERIFIED** | worker wire AFIDL 缺失 |
| v6 §24.18 Fence/Lease/OwnerGeneration | M5-WRITER-FENCE/OWNER-GENERATION/OWNERSHIP-LEASE | `af_durability::{JournalWriterFence,RunOwnershipRecord}`、`af_coordination_runtime::RunOwnershipLease` | fencing/ownership_fencing + IC-5 | **MODEL_VERIFIED（单进程）** | 分布式 lease/wire fence BLOCKED；禁止 RPO=0 声称 |
| v6 §24.19 Checkpoint（缓存非权威） | M5-CHECKPOINT（INTERNAL_MODEL） | `af_durability::CheckpointStateSnapshot` | checkpoint_recovery（9）、IC-6 | **INVARIANT_VERIFIED** | v6 §24.19 完整字段集未机器化 |
| v6 §22.10/§24.13 Effect/Receipt/Dispatch | M5-EFFECT-RECEIPT/DISPATCH-RECORD/RECONCILE-UNKNOWN | `af_effect_runtime::{ReceiptLedger,DispatchLog,RecoveryCapsule}` | receipt_recovery/adapter_gate/e2e_security + IC-4 | **SECURITY_GATE_TESTED（进程内）** | receipt/dispatch AFIDL、真实 provider 和解缺失 |
| v6 §24.22 Conformance Corpus | ORACLE_GAPS 9 行 + E2E_COVERAGE 8 行 | 无新 corpus；消费既有 spec/conformance | repo_check、`p9_chain_a_is_a_coordination_segment_not_full_e2e` | **GOLDEN_FROZEN 仅限静态 corpus；运行时 oracle BLOCKED×4/INTERNAL×5** | runtime golden 全 draft_blocked（TODO-ARTIFACT-003） |
| v6 §24.23 Compatibility/Upcaster | impact 报告 §6（无 CompatibilityManifest 制品） | 仅分析文档 `runtime-spec-registration-impact.md` | RCV 守卫（无 AFIDL 注册即无兼容声称） | **MISSING（TODO-ARTIFACT-006）** | internal_sha2→HashV1、/0-draft→@1 迁移需要 Edge/Upcaster |
| v6 §25.8 SpecificationReleaseManifest | impact 报告 §9 发布路径；readiness 聚合 RELEASE_BLOCKED | `runtime_readiness::{ReadinessSummary,MaturityLevel}` | `readiness_aggregate_is_release_blocked_today`（3 blocked/2 source/47 draft） | **RELEASE_BLOCKED** | v6 §25.8 16 项 RC 条件无一可由测试通过代替 |
| P9 Chain A 覆盖纠偏（任务 §9） | E2E_COVERAGE `P9-CHAIN-A = COORDINATION_SEGMENT_VERIFIED` | `runtime_contracts::E2E_COVERAGE` | `p9_chain_a_is_a_coordination_segment_not_full_e2e`、`no_chain_claims_durable_or_production_verification` | **SEGMENT_CLASSIFIED** | 无假适配层的完整 P4–P9 wire 级 E2E 仍 BLOCKED |
| P2 C-4 Staging 注册阻断 | KNOWN_CONFLICTS C-4（BLOCKED）+ 上下文守卫 | `ValidationContext::{opcode_area_registered,unauthorized_runtime_families,runtime_golden_draft_blocked}` | 三个 RCV-014 负例 + `frozen_corpus_and_registry_guards_are_unchanged` | **BLOCKED（原样）** | 需授权的 Analysis8 staging + portable golden 同批重物化 |

### 14.1 P10 检查面与成熟度结论

- 校验器 25 个 RCV 错误码覆盖任务 §6.1 全部 15 条要求与 §6.2 六条不变量链；
  负例全部断言具体 code（RCV-001…RCV-025），期望值手写于测试，不由被测器生成。
- 成熟度汇总（repo 实测）：RELEASE_BLOCKED=3（MISSING×2：WORKFLOW_VERSION/RUN_MANIFEST；
  CONFLICTED×1：EVENT_NAMING_MAP）、SOURCE_VERIFIED=2（PLAN_CORE/LOCKGRAPH）、
  DRAFT_ARTIFACT=47、MACHINE_REGISTERED/CONFORMANCE_FROZEN/RUNTIME_VERIFIED=0。
- 辅助成熟度维度不替换任何既有注册表状态；`distributed-runtime@1` 仍无声明环境，
  DISTRIBUTED/DURABLE/PRODUCTION_VERIFIED 保持零行（RCV-025 对无后端声称直接拒绝）。
- P2 C-4、P3 publishable（词法守卫 RCV-023）、P2 draft_blocked golden、Analysis8 staging、
  TODO-RETRIEVE-001..004、guardian/cgroup 全部原样保留；P10 零 registry/ABI/staging/golden 修改。

## 15. Plan / Journal Machine Contract Drafts & Independent Oracle（P11 追踪，2026-11-05）

> 依据：P11 任务 §0–§18；v6 §14–§15、§22.2–22.8、§23、§24.1–24.6、§24.21–24.23、§25.8；
> SPEC §3、§9、附录 A。
> 实现载体：扩展 `af-spec`（不新建竞争性注册系统）：`runtime_drafts.rs`（未注册 Plan/Journal
> 候选机器合同、Draft Parser、DCV-001..018 校验、12 条 CC 跨合同规则、internal_sha2→HashV1
> 迁移清单）、`runtime_oracle.rs`（21 个独立 Oracle case、OCV-001..008、无 GOLDEN_FROZEN）；
> spec-check 新增 `runtime-drafts` / `runtime-drafts export {journal|plan|oracle}` 子命令。
> 草案制品：`docs/implementation/drafts/runtime-plan-journal/`（3 个 JSON bundle + README，
> 位于 `spec/idl` 之外，规范性 AFIDL parser 不编译它们）。
> 状态纪律：**NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE**；不分配
> SpecificationId/RuleId/ABI/domain，不修改 `spec/registry/**`、rule-areas、staging、golden。
> 行格式：`source → draft_artifact → code_symbol → test → status → blocker`。

| source | draft_artifact | code_symbol | test | status | blocker |
|---|---|---|---|---|---|
| v6 §24.2–24.3 Plan 语义输入（§5.2） | `plan-family.draft.json`（9 草案合同，4 语义输入字段） | `runtime_drafts::{PLAN_CONTRACT_DRAFTS,PLAN_PAYLOAD_FIELDS,PLAN_NON_SEMANTIC_OBJECTS}` | `sourcemap_and_physical_objects_never_enter_plan_digest`、`plan_and_lockgraph_drafts_validate` | **DRAFT_PARSED / NOT_WIRE** | 正式 field_no 未授权；payload edition tag 为实现 DRAFT |
| v6 §24.1 HashV1 domain 复用 | plan-core / lock-graph 已注册 domain（零新增 domain） | `PlanContractDraft::digest_domain`、`validate_plan_drafts`（DCV-010） | `plan_digest_domains_are_the_registered_pair`、`unregistered_digest_domain_in_a_plan_draft_is_rejected` | **DOMAIN_VERIFIED / PAYLOAD_BLOCKED** | domain 登记 ≠ payload ABI 冻结；无 digest golden |
| P3 §E 发布门三 blocker | PLAN-DRAFT-PUBLICATION-CONSTRAINTS | `af_compiler::PlanCore::publishable`（未修改）+ DCV/RCV-023 双守卫 | `p3_publish_gate_is_still_closed`、P10 `p3_publish_gate_keeps_its_three_blockers` | **GATE_CLOSED** | 三 blocker 原样；P11 只增诊断证据不开门 |
| v6 §22.5 envelope 15 字段（§6 强制差异检查） | `journal-family.draft.json` envelope_fields（15，v6 顺序） | `ENVELOPE_FIELD_DRAFTS`、`EnvelopeFieldDraft` | `envelope_has_exactly_the_15_audited_fields_in_v6_order`、`missing_envelope_field_is_rejected`、`unknown_envelope_field_is_a_parse_failure` | **DRAFT_PARSED / NOT_WIRE**；P10“14 字段”文档缺陷已纠正 | 字段 wire 类型/基数/digest inclusion 未冻结 |
| v6 §24.5 EventId≠EventKey≠JournalSeq（§6.1） | 三字段身份角色（EVENT_ID/EVENT_KEY/JOURNAL_SEQ）+ Run/Epoch 双绑定 | `IdentityRole`、`validate_envelope_drafts`（DCV-013） | `event_id_event_key_journal_seq_are_distinct_roles` | **INVARIANT_DRAFT** | 身份派生算法与 wire 形式缺失 |
| v6 §24.5 Candidate≠Fact（§6.2） | 4 个 acceptance-only 字段禁令 | `CANDIDATE_FORBIDDEN_FIELDS`、DCV-012 | `candidates_cannot_forge_canonical_fields`、`candidate_forgery_in_a_bundle_is_rejected` | **SECURITY_GATE_TESTED** | durable ingress wire schema 缺失 |
| v6 §22.5/§24.5 22 事件（§7.1） | event_payloads（22 条逐项草案，39 个已知参考字段） | `EVENT_PAYLOAD_DRAFTS`、`PayloadFieldDraft`、DCV-008 | `payload_drafts_match_the_frozen_22_family_exactly`、`a_23rd_event_is_rejected`、`removing_an_event_breaks_the_closure`、`duplicate_event_name_is_rejected`、`every_payload_tracks_its_missing_machine_fields` | **NAME_CLOSURE_FROZEN / SHAPE_DRAFT** | 22 名称完整 ≠ 22 payload schema 完整；全部 REFERENCE_TYPE_ONLY |
| v6 §24.5/§22.5 NAMING-1（§7.2） | naming_aliases（7 对，wire_alias_authorized 全 false） | `NAMING_ALIASES`、DCV-009 | `prose_alias_is_never_an_authorized_wire_event`、`alias_marked_as_wire_authorized_is_rejected`、`naming1_remains_open_and_explicit` | **MAPPED / CONFLICT_OPEN** | 映射非 wire alias 授权；待 NORMATIVE_RETRIEVAL |
| v6 §24.6 五决策映射（§7.3） | 22 payload 中 5 个决策事件与 DECISION_EVENT_MAP 对齐 | `cross_contract_checks` CC-7 | `decision_event_mapping_covers_the_five_concepts`、`command_ack_heartbeat_progress_are_not_canonical_events` | **INVARIANT_DRAFT** | decision payload AFIDL 缺失 |
| v6 §24.1/§8.2 ACE1+HashV1 闭包（§8） | EXACT_DRAFT oracle 2 例（公式/域分离，复用冻结 corpus） | `runtime_oracle`、`af_core::hash_v1`（未重实现） | `oracle_bundle_parser_roundtrip`、`no_oracle_case_carries_expected_bytes_or_a_frozen_claim` | **CORPUS_REUSED / GOLDEN_BLOCKED** | canonical journal/plan bytes 未定义，不得生成 digest golden |
| §8.3 internal_sha2 迁移 | DIGEST_MIGRATION_INVENTORY（12 行，全部 versioned_migration_required=true） | `validate_digest_migration`（DCV-011） | `internal_digest_skipping_migration_is_rejected` | **MIGRATION_MAPPED / NO_BEHAVIOR_CHANGE** | 无存储迁移；Compatibility Edge 待授权 |
| §9 独立 Oracle（§9.2 case schema） | `oracle-cases.draft.json`（21 case：STATIC×7/NEGATIVE×8/INVARIANT×4/EXACT_DRAFT×2） | `OracleCase`、`validate_oracle_cases`（OCV-001..008）、`parse_oracle_bundle` | `oracle_cases_are_independent_of_the_implementation`、`oracle_case_ids_are_unique_and_well_formed`、`oracle_case_kind_distribution_is_stable` | **INDEPENDENT_DRAFT / ZERO_GOLDEN_FROZEN** | expected 全部独立于被测实现；freeze 资格保持 BLOCKED |
| §10 跨合同一致性（12 规则） | CC-1..CC-12 机器检查 | `cross_contract_checks` | `cross_contract_twelve_rules_all_pass_on_embedded_data` + 各 tamper 负例 | **INVARIANT_VERIFIED（草案层）** | 规则为静态/侧态约束，不依赖 production reducer |
| §11.2 与 P10 Register 对接 | P10 52 合同 ID 零改名；仅 M2-JOURNAL-ENVELOPE 标题修正 14→15 并重导 JSON 投影 | `runtime_contracts::CONTRACT_INVENTORY`（状态枚举未变） | P10 `real_inventory_validates_cleanly_over_the_repo` 保持通过 | **INTEGRATED / NO_STATUS_PROMOTION** | INTERNAL_MODEL 未被提升为 FROZEN_MACHINE_DEFINED |
| §11.3/§12 发布门与注册影响 | 编号需求实测：journal 76（15+22+39）、plan 9 草案记录；MACHINE_REGISTERED=0 | `journal_numbering_demand`/`plan_numbering_demand`、ReadinessSummary | `numbering_demand_is_computed_not_estimated`、`p10_readiness_gate_stays_release_blocked_with_drafts`、`draft_to_registered_transition_is_illegal_without_authorization` | **RELEASE_BLOCKED（聚合不变）** | AFIDL_NUMBERING/STAGING_REMATERIALIZATION/GOLDEN_FREEZE 授权均未取得 |

### 15.1 P11 明确未达成的状态词

- `MACHINE_REGISTERED` / `CONFORMANCE_FROZEN` / `RUNTIME_VERIFIED`：**零行**。草案可被 Draft Parser
  解析不等于正式 AFIDL；规范 AFIDL grammar 强制 field/case 编号，正式路径标记 NUMBERING_REQUIRED。
- `GOLDEN_FROZEN`（runtime）：**零行**；21 个 oracle case 全部 `has_expected_bytes=false`，
  freeze 资格为 BLOCKED 或 ELIGIBLE_WHEN_DEPENDENCY_LANDS。
- 未新增 SpecificationId（74 不变）、RuleId（531 不变）、ABI assignment（775 不变）、
  digest domain（14 不变）、opcode/event/command/decision 词汇（13/22/11/5 不变）。
- P2 C-4（OPCODE area 阻断）、NAMING-1、P3 三发布 blocker、Analysis8 staging、portable golden、
  P2 runtime-golden draft_blocked、TODO-RETRIEVE-001..004、guardian/cgroup 全部原样保留。

## 16. Field-Level Normative Closure & Independent Oracle Evidence（P12 追踪，2026-11-05）

> 依据：P12 任务 §0–§18；v6 §14–§15、§22.2–22.8、§23、§24.1–24.6、§24.21–24.23、§25.8；SPEC §9。
> 实现载体：扩展 `af-spec`（无第二套注册体系）：`runtime_closure.rs`（证据五等级、15 闭包条件、
> 四闭包状态、FCV-001..014、Digest Material Manifest、AM-1..AM-8 权威矩阵、22 事件闭包表）、
> `runtime_oracle.rs` 可执行 Runner（FROZEN_STATIC/DRAFT_STRUCTURAL/RUNTIME_WIRE 三层、
> ODV-001..009 漂移检测）、`runtime_registration.rs`（RRV-001..006、76/9 需求重算、复用原语映射）；
> spec-check 新增 `field-closure` / `field-closure export {closure|registration}`。
> af-compiler 新增 6 个 `p12_*` 双向变异测试。全部制品 INTERNAL/NON-NORMATIVE，零 registry/ABI/domain 变更。
> 行格式：`source → field → schema candidate → validation → oracle → status → blocker`。

| source | field/object | schema candidate | validation | oracle | status | blocker |
|---|---|---|---|---|---|---|
| v6 §24.1–24.2 Plan digest 材料（§4） | 4 语义组件 + 2 Manifest | PLAN-DM-01..04、DIGEST_MATERIAL_MANIFESTS | FCV 评估（C10 CanonicalEncoding BLOCKED） | p12 变异测试 6 例（domain 分离/保序/改义/公开面/发布门） | **FIELD_PARTIAL**；两 domain 已注册、payload 为 DRAFT | edition tag 未规范冻结，无 plan golden |
| v6 §22.5 envelope 15 字段（§5） | ENV-01..15 逐字段 15 条件 | field-closure.draft.json 投影 | FCV-001..014 + AM-1..AM-8 + DCV-012 | 结构 oracle INV-01..03 | 2 FIELD_BLOCKED 证据 UNSPECIFIED（logical_time/committed_at）、其余 PARTIAL/BLOCKED；**FIELD_CLOSED=0** | wire 类型/C10 编码/C11 digest inclusion |
| v6 §24.5 三身份分离（§5.2） | event_id/event_key/journal_seq | 三字段三角色（RUN_EPOCH 双绑定合法） | FCV-013 + DCV-013 | OC-JRN-INV-01 可执行 | **INVARIANT_DRAFT** | 身份派生算法未冻结 |
| v6 §24.5 Candidate≠Fact（§5.3） | 4 canonical-only 字段 | CANDIDATE_AUTHORITY_MATRIX 8 规则 | AM-1..8（DCV-012/DCV-001/结构不可能） | OC-JRN-INV-03、candidate_forgery 负例 | **SECURITY_GATE_TESTED** | durable ingress wire 缺失 |
| v6 §22.5/24.5 22 payload（§6） | 22 事件 + 39 参考字段 | EVENT_PAYLOAD_DRAFTS 闭包表 | 5 BLOCKED/17 PARTIAL，CC-12 禁 NORMATIVE_TYPE_KNOWN | OC-JRN-STATIC-02、ODV-004 | **NAME_CLOSURE_FROZEN / SHAPE_BLOCKED** | payload AFIDL 全缺；NAMING-1 显式 |
| v6 §24.21/§23 Oracle 纪律（§7） | hash-v1/negative/separation corpus | 独立 Python corpus（只读） | Runner 38 FROZEN_STATIC verdict | 跨实现 Rust hash_v1 == Python expected，全 pass；篡改/缺 provenance 负例 | **CROSS_IMPLEMENTATION_VERIFIED（静态层）** | runtime wire oracle 不存在 |
| P11 21 oracle case 可执行化（§7.2） | STATIC×7/NEGATIVE×8/INVARIANT×4/EXACT_DRAFT×2 | runtime_oracle Runner | OCV-001..008 + 20 STRUCTURAL verdict | 全 pass；EXACT_DRAFT 不计 frozen exact | **DRAFT_STRUCTURAL** | expected bytes 全缺 |
| §7.4 九类漂移 | baseline vs candidate bundle | detect_bundle_drift 纯函数 | ODV-001..009 | 字段集/类型/requiredness/变体/序/domain/身份/golden/reference 负例 | **DRIFT_DETECTOR_LIVE** | 仅草案层，无 wire 漂移面 |
| §9 ABI 编号复核 | journal 76 / plan 9 | registration-request.draft.json | RRV-001..006，需求与 P11 基线一致 | numbering_ready 全 false | **REVIEW_ONLY / NOT_ALLOCATED** | AFIDL_NUMBERING 授权未取得 |
| §10 P10 Readiness 集成 | 52 P10 合同零改名 | closure 证据不提升正式成熟度 | MACHINE_REGISTERED=0 断言 | 聚合仍 RELEASE_BLOCKED | **GATE_CLOSED** | C-4/NAMING-1/P3 blocker/durable backend |
| P3 发布门（§4.4） | 三 PublishBlocker | publishable() 未改 | RCV-023 + p12_publish_gate 测试 | token 序列冻结匹配 | **GATE_CLOSED** | 三 blocker 无一项满足正式冻结条件 |

### 16.1 P12 闭包汇总与未达成状态词

- 实测分布（field-closure 子命令输出）：FIELD_CLOSED=0、FIELD_PARTIAL=17、FIELD_BLOCKED=24、
  FIELD_CONFLICTED=0；Oracle verdict 60 全 pass（frozen_static=38、structural=20、runtime_wire=2 不合格标记）。
- 不可宣称：MACHINE_REGISTERED/CONFORMANCE_FROZEN/RUNTIME_VERIFIED/GOLDEN_FROZEN（runtime）均零行；
- 无新增 SpecificationId（74 不变）、RuleId（531）、ABI（775）、digest domain（14）、
  词汇（13/22/11/5）；C-4、NAMING-1、P2 draft_blocked、P3 三 blocker、TODO-RETRIEVE、guardian/cgroup 原样。

## 17. Canonical Encoding Preflight & Normative Decision Dossier（P13 追踪，2026-11-05）

> 依据：P13 任务 §0–§17；v6 §14–15、§22.2–22.8、§23、§24.1–24.6、§24.21–24.23、§25.8。
> 实现载体：`af-spec` 新增 `runtime_preflight.rs`（C10-01..08/C11-01..07 子问题、7 轴参与矩阵、
> EPV-001..010、实验性 ACE1 编码器、跨实现 Oracle Runner）与 `runtime_decisions.rs`
> （ND-01..ND-12、十阶段依赖 DAG、NDV-001..006）；`tools/draft-canonical-oracle.py`
> 独立 Python 生成器（stdlib only）；spec-check 新增 `canonical-material` 子命令。
> 制品位于未注册 `docs/implementation/drafts/runtime-canonical-material/`，标记
> EXPERIMENTAL_BYTES/NOT_NORMATIVE/NOT_WIRE/NOT_GOLDEN。
> 行格式：`source → candidate artifact → code symbol → oracle/test → status → blocker`。

| source | candidate artifact | code symbol | oracle/test | status | blocker |
|---|---|---|---|---|---|
| v6 §24.1 ACE1 grammar（§6） | 实验 draft shape（仅原语字段） | `encode_experimental`、`ExperimentalDraftShape` | 9 Python case + 3 hashprobe，Rust 12 verdict 全 pass | **EXPERIMENTAL_BYTES** | 复合业务 payload EPV-003 阻断 |
| P12 C10/C11 BLOCKED（§3） | 8+7 子问题 verdict（15 envelope 字段） | `ENVELOPE_PREFLIGHT`、`SubIssueVerdict` | `all_fifteen_envelope_fields_have_seven_axis_participation` | **BLOCKED 细分可追踪** | C10-06/C11-01 等仍无规范字节依据 |
| v6 §22.5 参与关系（§5.2） | 7 轴 INCLUDED/EXCLUDED/UNDECIDED 矩阵 | `participation_counts` | preflight.draft.json 字节钉死 | UNDECIDED 显式保留（如时间字段 digest 轴） | ND-07/ND-08 裁定前不得决定 |
| 独立 Python hashlib/ACE1 实现（§7） | draft-encoding-oracle.json | `run_draft_encoding_oracle` | 篡改 expected/删 marker/伪 provenance 负例 | **CROSS_IMPLEMENTATION（草案层）** | 非 frozen runtime golden |
| v6 §25.8 + 编号/Golden 顺序（§9） | 十阶段 dependency DAG | `DEPENDENCY_STAGES`、`validate_decisions` | 无环/悖论顺序测试 NDV-005 | **ORDER_RESOLVED** | 各 gate 授权未取得 |
| ND-01..ND-12（§8） | normative-decisions.draft.json | `NORMATIVE_DECISIONS`（ratified=0） | `no_decision_is_ratified`、影响分析测试 | OPEN/REVIEW/BLOCKED 混合 | 无一项可自行 RATIFIED |
| P10 Readiness（§11.1） | 实验成功不提升成熟度 | spec-check canonical-material 聚合断言 | `experimental_success_does_not_change_release_readiness` | **RELEASE_BLOCKED 不变** | AFIDL/Golden/C-4/durable backend |

### 17.1 P13 明确未达成的状态词

- 无 NORMATIVE_CANONICAL_ENCODING、无 FROZEN_RUNTIME_GOLDEN、无 RATIFIED decision；
- 未新增 SpecificationId（74）、RuleId（531）、ABI（775）、digest domain（14）、词汇（13/22/11/5）；
- 实验字节仅存在于 drafts 区，`spec/idl`、registry、staging、portable/ opcode golden 零修改；
- C-4、NAMING-1、P3 三 blocker、TODO-RETRIEVE、guardian/cgroup 原样；P12 FIELD_CLOSED=0 结论未被实验推翻。

## 18. Normative Decision Adjudication Preflight（P14 追踪，2026-11-05）

> 依据：P14 任务 §0–§18；v6 §22.5、§24.1–24.6、§24.21–24.23、§25.8；P10–P13 报告。
> 实现载体：`af-spec` 新增 `runtime_adjudication.rs`（权威等级、review 状态机、22 候选 11 轴
> 语义剖面、比较引擎、CE-01..CE-10 反例、ND-10 domain 安全分析、决策依赖图、六审批包、
> 七分类兼容性证明、ADV-001..015、独立 Oracle Runner）；`tools/decision-review-oracle.py`
> 独立 Python 生成器（stdlib only）；spec-check 新增 `decision-review` 子命令。
> 制品位于未注册 `docs/implementation/drafts/runtime-decision-review/`，四份 draft 均带
> NON_NORMATIVE/NOT_REGISTERED/NOT_WIRE/NOT_GOLDEN 标记。
> 行格式：`source → candidate → code → test → review_status → approval_dependency`。

| source | candidate | code symbol | test | review_status | approval_dependency |
|---|---|---|---|---|---|
| P13 ND-01..12 dossier（§2/§3） | 12 行 status audit，ND-08 discrepancy 显式记录 | `STATUS_AUDIT`、`map_p13_status` | `status_audit_covers_all_twelve_decisions_with_nd08_discrepancy` | BLOCKED/REVIEWABLE/APPROVAL 混合，无提升 | 无（审计层） |
| v6 §24.2 + P3 plan/lockgraph（§5） | ND-01/C-A vs C-B、ND-02/C-A vs C-B | `compare_candidates`、`duplicate_edge_policy_outcomes` | `plan_candidates_differ_on_semantic_axes`、`duplicate_edge_policies_are_observably_distinct` | REVIEWABLE（AP-01） | AFIDL_NUMBERING |
| v6 §22.5/§24.5 + AM-1..8（§6） | ND-03 单 record vs 双类型；ND-11 u32 fail-closed | `verify_candidate_material_boundary`、`ShapeProfile` | `candidate_material_cannot_carry_assigned_fields`、`unknown_payload_version_and_unsupported_variant_fail_closed` | REVIEWABLE（AP-02） | AFIDL_NUMBERING；ND-11→ND-03 阻断边 |
| v6 §24.1/§24.5 + P5（§7） | ND-05/06/10 身份与去重候选 | `dedupe_verdict`、`identity_slot_guard`、`DEDUPE_DOMAIN_ANALYSIS` | `dedupe_verdict_duplicate_conflict_independent`、`identity_slot_confusion_is_detected`、`nd10_domain_analysis_records_six_questions_without_selection` | ND-06 APPROVAL_REQUIRED；ND-05 BLOCKED；ND-10 OPEN | ND-10→ND-06→ND-03；domain 裁定 |
| v6 §22.5/§24.4（§8） | ND-04/07/08/12 缺源清单 | review 门禁 G1..G7、`formal_encoding_readiness` | `formal_encoding_is_blocked_while_dependencies_are_unresolved`、`time_semantics_cannot_be_promoted_from_implementation_guess` | DEFERRED_MISSING_SOURCE / EXTERNAL_GATE | ND-09→ND-04、ND-08→ND-07、NORMATIVE_RETRIEVAL |
| 独立 Python 反例语料（§9） | 12 case + 2 hash 前缀探针 = 14 verdict | `run_decision_review_oracle`、`DecisionOracleVerdict` | `python_expected_matches_rust_actual_for_every_review_case` + 5 篡改负例（ADV-014） | CROSS_IMPLEMENTATION（草案层） | 非 frozen runtime golden |
| P13 十阶段 DAG（§10） | 6 决策间阻断边 + 6 可拆分性结论 | `DECISION_DEPENDENCY_EDGES`、`detect_cycle`、`BATCH_SPLITTABILITY` | `dependency_graph_is_acyclic_and_synthetic_cycles_are_detected`、`splittability_answers_the_six_batching_questions` | 无环；人工批准不计机器满足 | 外部 gate 单列 |
| 消费者事实（§11） | 22 条七分类兼容性评估 | `COMPATIBILITY_ASSESSMENTS`、`overstates_production_change` | `every_candidate_has_a_compatibility_proof_without_overstatement`、`no_present_tense_production_upcaster_is_claimed` | 无当下生产迁移负担 | Upcaster 仅 FUTURE_EDGE |
| §12 审批包 | AP-01..AP-06（12 ND 恰好各属一包） | `APPROVAL_PACKETS`、`packet_is_complete` | `six_packets_partition_the_twelve_decisions`、`reviewable_packets_contain_no_unresolved_decision` | 2 REVIEWABLE / 2 BLOCKED / 1 DEFERRED / 1 EXTERNAL | 用户逐包批准，禁止自动 RATIFIED |
| P10/P3 发布门（§12.2） | 聚合 RELEASE_BLOCKED、MACHINE_REGISTERED=0、FIELD_CLOSED=0 | `verify_release_gate` | `release_gate_stays_closed` | **RELEASE_BLOCKED 不变** | C-4/NAMING-1/P3 blocker 未解除 |

### 18.1 P14 稳定错误码（ADV-001..015）

ADV-001 重复候选 ID；002 缺规范来源；003 候选差异未分析；004 非法 RATIFIED；005 状态/投影不一致；
006 决策依赖环；007 阻断未决却声称可正式编码；008 domain/身份槽混淆；009 时间语义猜测提升；
010 未授权 wire 别名；011 缺兼容性证明/迁移夸大；012 审批包不完整；013 未授权注册表变更；
014 draft 冒充 golden；015 发布门错误开放。全部负例在 `tests/decision_review.rs`（48 测试）中断言具体码。

### 18.2 P14 明确未达成的状态词

- 无 RATIFIED decision/packet（`ratified_decisions=0`、`ratified_packets=0`）、无正式 AFIDL/ABI 编号；
- 未新增 SpecificationId（74）、RuleId（531）、ABI（775）、digest domain（14）、词汇（13/22/11/5）；
- 反例字节仅存在于 drafts 区；registry、`spec/idl`、staging、portable/ opcode golden 零修改；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、聚合 RELEASE_BLOCKED；C-4、NAMING-1、P3 三 blocker 原样；
- ND-08 保持 BLOCKED_MISSING_SOURCE（P13 报告 §N 分类错误已订正，状态字符串未被用于掩盖缺口）。

## 19. Canonical Schema Decision Closure（P15 追踪，2026-11-05）

> 依据：P15 任务 §0–§20；v6 §14–15、§22.2–22.8、§23、§24.1–24.6、§24.21–24.23、§25.8；P10–P14 成果。
> 实现载体：`af-spec` 新增三个职责分离模块——`runtime_schema_closure.rs`（方向授权、PlanCore 字段合同、
> 重复边三策略模拟器、envelope 双类型矩阵、ND-06 前置、SCV-001..017、独立 Oracle Runner）、
> `runtime_version_scope.rs`（三层版本作用域、五值解析候选、七条 replay 规则）、
> `runtime_approval_evidence.rs`（P15 审批包拆分）；`tools/schema-closure-oracle.py`
> 独立 Python 生成器（stdlib only，53 case，实验 A-E）；spec-check 新增 `schema-closure` 子命令。
> 制品位于未注册 `docs/implementation/drafts/runtime-schema-closure/`（5 份 Rust/投影 + 1 份 Python 语料 + README）。
> 行格式：`source → direction_authorization → draft_artifact → code → test → closure_status → blocker`。

| source | direction | draft artifact | code | test | closure_status | blocker |
|---|---|---|---|---|---|---|
| AUTH-DIRECTION-01（§1） | ND-01/C-B AUTHORIZED | plan-candidate-schema.draft.json | `AUTHORIZED_DIRECTIONS`、`PLAN_CANDIDATE_FIELDS`、`check_direction_claim` | item_01/02/03、SCV-001/002 | DIRECTION_AUTHORIZED，非 RATIFIED | field_no、exact bytes、P3 digest 冻结 |
| v6 §24.2 + P3 plan（§5） | 同上 | 五字段 14 属性合同 + 九类排除 | `verify_plan_exclusions`、`verify_plan_field_contract` | item_04/05/08/10 | 原语可实验编码；复合 NOT_EXECUTABLE | digest-ref record 编号 |
| AUTH-HOLD-02（§6） | ND-02/C-B ON_HOLD | duplicate-edge-policy.draft.json | `apply_duplicate_policy`、`simulate_plan_closure`、`lockgraph_plancore_divergence_demo` | item_11..20（24 Python case） | 三策略可执行，政策未裁定 | edge identity 机器定义、用户裁定 |
| v6 §22.5/§24.5 + P5（§7） | ND-03/C-B AUTHORIZED | envelope-dual-type.draft.json | `ENVELOPE_FIELD_MATRIX`、`validate_candidate_fields`、`validate_committed_envelope`、`validate_run_epoch_binding` | item_21..28、ENV-NEG-01..10 | 双类型矩阵可审查；非 AFIDL | 两 record field_no |
| AUTH-DIRECTION-03（§8） | ND-11/C-A AUTHORIZED（scope 未批） | version-scope.draft.json | `VersionRegistryCandidate`、`resolve`、`reject_draft_promotion`、`classify_recovery` | item_29..36（12 Python case） | u32/fail-closed 可执行；作用域开放 | 作用域选择、upcaster 制品 |
| v6 §22.5 + P5（§9） | ND-06 NOT_AUTHORIZED | packets/plan 文档内字段候选 | `EVENT_KEY_CANDIDATE_FIELDS`、`event_key_stable_under_takeover`、`nd06_formal_completion_allowed` | item_41、KEY-* case | 前置审查完成；硬依赖保留 | ND-03 闭包、ND-10 domain |
| 独立 Python 语料（§11） | — | schema-closure-oracle.json（53 case） | `run_schema_closure_oracle` | item_37..39 + 篡改负例 | CROSS_IMPLEMENTATION（草案层） | 非 frozen runtime golden |
| P14 六包（§14） | 拆分不自动批准 | approval-packets-p15.draft.json | `P15_APPROVAL_ITEMS`（9 item） | item_40..42 | ratified_items=0 | 逐包用户裁定 |
| P10/P3 发布门（§13） | 无授权变化 | schema-closure 门禁 | `validate_schema_closure`、SCV-013/014 | item_43..46 | **RELEASE_BLOCKED 不变** | C-4/NAMING-1/P3 blocker |

### 19.1 P15 稳定错误码（SCV-001..017）

SCV-001 未授权候选伪装已选；002 方向冒充 RATIFIED；003 重复边政策未定义却声明完成；004 重复边分歧未记录；
005 缺机器类型；006 缺规范排序；007 candidate 伪造 canonical 字段；008 作用域未明确却声明 frozen；
009 未知版本被默认接受；010 draft token 提升正式版本；011 无独立 oracle 却声称 exact；012 审批依赖未满足；
013 未授权 registry/ABI 变化；014 发布门错误开放；015 committed envelope 缺字段；016 payload digest 不匹配；
017 未知 event variant/durable field。负例在 `tests/schema_closure.rs`（54 测试）断言具体码。

### 19.2 P15 明确未达成的状态词

- 无 RATIFIED、无正式 AFIDL/ABI 编号（仍 74/531/775）、无新增 digest domain（14）、词汇不变（13/22/11/5）；
- P14 四份 decision-review 投影字节零漂移（decision-review 门禁持续通过）；P3 `LockGraph::build`/PlanCore 行为未改；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、聚合 RELEASE_BLOCKED；新字节仅存在于 drafts 区；
- registry、`spec/idl`、staging、portable/P2 golden、Analysis8 零修改；ND-02 与版本作用域仍待用户裁定。

## 20. Contract Alignment & Versioned Replay（P16 追踪，2026-11-06）

> 依据：P16 任务 §0–§20；v6 §14–15、§22.2–22.8、§23、§24.1–24.6、§24.18–19、§24.21–23、§25.8；P10–P15 成果。
> 实现载体：`af-spec` 新增 `runtime_contract_alignment.rs`（ACV-001..016、Edge Identity、带前置 NORMALIZE、
> 跨合同检查、对齐补丁、独立 Oracle Runner、投影）与 `runtime_version_replay.rs`（VersionBinding、R1-R10、
> 三作用域 replay）；`af-compiler` 新增两个真实 digest 传递集成测试；`tools/contract-alignment-oracle.py`
> 独立 Python 生成器（stdlib，43 case，实验 A-F）；spec-check 新增 `contract-alignment` 子命令。
> 制品位于未注册 `docs/implementation/drafts/runtime-contract-alignment/`（5 份投影 + 1 份 Python 语料 + README）。
> 行格式：`source → authorization → candidate → code → actual test → oracle → status → blocker`。

| source | authorization | candidate | code | test | oracle | status | blocker |
|---|---|---|---|---|---|---|---|
| AUTH-P16-01（§4） | ND-02 NORMALIZE AUTHORIZED | duplicate-normalization.draft.json | `normalize_edges`、`normalize_is_*`、`EDGE_IDENTITY_COMPONENTS` | contract_alignment 23 测试、NORM-01..08 | 实验 A（8 case） | 方向授权，非 RATIFIED | 4 项 UNDECIDED 身份组件、edge 编号 |
| v6 §24.2 + P3 真实管线（§5） | 无新授权 | digest-propagation.draft.json（关系 token，无 hex golden） | `EXPECTED_DIGEST_RELATIONS`、`PROPOSED_COMPILER_ALIGNMENT_PATCH`（applied=false） | af-compiler G-A/G-B/G-C 集成测试 | 实验 B（5 case，内部关系验证） | ACTUAL digest 仅测试内观察；补丁未应用 | 补丁批准与兼容边 |
| AUTH-P16-02（§7/§8） | ND-11 三层分离 AUTHORIZED | replay-safety.draft.json | `VersionBinding`、`evaluate_replay`、`reject_mutable_latest`、`reject_draft_replay` | R1-R10 表测试、replay 判定测试 | 实验 C/D（16 case） | 方向授权；wire 位置未冻结 | 三层 wire location、Upcaster Registry |
| §10 ND-06 修订 | 无 RATIFIED | event-key-boundary.draft.json（P15 投影不动 + revision diff） | `verify_event_key_boundary`（ACV-013）、`REVISED_EVENT_KEY_FIELDS` | KEY-01..07 边界测试 | 实验 E（7 case） | 边界可执行；派生规则未裁定 | ND-03 闭包、ND-10 OPEN |
| §9 ND-03/C-B（继承 P15） | 维持 P15 授权 | P15 envelope 矩阵复用 | P15 SCV 守卫不回归 | ENV/AUTH 负例 | 实验 F（7 case） | 双类型方向不变 | 双 record 编号 |
| §11 跨合同 | — | contract-alignment.draft.json | `run_cross_contract_checks`（12 检查，CC-04 BLOCKED） | 11 PASS/1 BLOCKED 断言 | — | BLOCKED_MISSING_MACHINE_CONTRACT 显式化 | family/baseline 机器契约 |
| P10/P3 发布门（§13） | 无授权变化 | 八门禁 | `validate_contract_alignment` ACV-015/016 | 发布门/冻结计数测试 | 篡改 expected/provenance/GOLDEN 负例 | **RELEASE_BLOCKED 不变** | C-4/NAMING-1/P3 blocker |

### 20.1 P16 稳定错误码（ACV-001..016）

ACV-001 未授权设计选择；002 方向冒充 RATIFIED；003 Edge Identity 不完整；004 非同身份边被归一化；
005 冲突被去重掩盖；006 LockGraph/PlanCore digest 关系错误；007 模拟 identity 冒充真实 P3 digest；
008 三层版本被合并；009 未知版本被放行；010 replay 使用 mutable latest；011 无 upcaster 执行转换；
012 candidate 伪造 canonical authority；013 DeliveryId 进入 EventKey；014 无机器 schema 声称 exact；
015 未授权 registry/ABI 修改；016 发布门错误开放。负例在 `tests/contract_alignment.rs` 断言具体码。

### 20.2 P16 明确未达成的状态词

- 无 RATIFIED、无正式 AFIDL/ABI 编号（74/531/775 不变）、无新增 digest domain（14）、词汇不变（13/22/11/5）；
- P3 生产身份算法零修改（`LockGraph::build`、`plan_core_payload` 原样）；P14/P15 投影字节零漂移（八门禁证明）；
- 真实 digest hex 不进入 spec 侧 draft/golden；FIELD_CLOSED=0、MACHINE_REGISTERED=0、RELEASE_BLOCKED；
- registry、`spec/idl`、staging、portable/P2 golden、Analysis8 零修改；ND-02 政策 RATIFIED 与版本 wire 位置仍待用户裁定。

## 21. LockGraph Direct-Input Safety / Alignment Preflight / Version Wire Binding（P17 追踪，2026-11-06）

> 依据：P17 任务 §0–§23；v6 §24.1–24.6、§24.18–19、§24.22–23、§25.8；P10–P16 成果。
> 实现载体：`af-spec` 新增 `runtime_lockgraph_entry_audit.rs`（LEV-001..016、E1-E10 入口表面、D1-D10 发现、
> Edge Identity 深审）、`runtime_contract_preflight.rs`（补丁准入、Current/Proposed 矩阵、隔离因果）、
> `runtime_version_wire_binding.rs`（V-A/V-B/V-C、Epoch 绑定、Migration/Takeover、R1-R10、CC17-01..16、
> Oracle Runner、投影）；`af-compiler` 新增 `tests/lockgraph_direct_input.rs`（真实构造器 D1-D10，11 测试）；
> `tools/lockgraph-preflight-oracle.py` 独立 Python 生成器（stdlib，55 case，实验 A-G）；spec-check 新增
> `lockgraph-version-preflight` 子命令。制品位于未注册
> `docs/implementation/drafts/runtime-lockgraph-preflight/`（7 份投影 + 1 份 Python 语料 + README）。
> 行格式：`source → authorized_direction → artifact → code → test → evidence_level → blocker`。

| source | authorized_direction | artifact | code | test | evidence_level | blocker |
|---|---|---|---|---|---|---|
| v6 §24.2 + P3 真实源码（§4） | 无新授权 | entry-surfaces.draft.json | `LOCKGRAPH_ENTRY_SURFACES`、`EntryReachability`（LEV-001） | lockgraph_preflight 29 测试（含继承的 P15 禁字段守卫）、D1-D10 真实测试 | IMPLEMENTATION_OBSERVED（10 表面全分类） | 未来新 crate 需复审 E10 |
| 任务 §5 D1-D10 | ND-02 NORMALIZE（继承） | entry-surfaces.draft.json | `DIRECT_INPUT_FINDINGS`、`DirectInputEvidence`（LEV-005） | `lockgraph_direct_input.rs` 11 测试 | ACTUAL_P3_OBSERVATION | D3/D5/D7/D8 结构不可达即断点 |
| 任务 §6 Edge Identity | 无 RATIFIED | edge-identity.draft.json | `EDGE_IDENTITY_COMPONENT_AUDITS`、`normalize_safety_precondition`（LEV-003） | 组件审计/前置测试 | SOURCE_DERIVED + IMPLEMENTATION_OBSERVED | 3 组件 BLOCKED_MISSING_SOURCE |
| 任务 §7 补丁准入 | 禁止应用补丁 | patch-impact.draft.json | `assess_patch_admission`=PATCH_PARTIAL、AC1-AC8（LEV-006） | 准入/矩阵测试 | REVIEW_ONLY（applied=false） | AC1/AC5/AC7 |
| 任务 §7.4 隔离因果 | 无 | patch-impact.draft.json | `ISOLATED_DIGEST_CAUSALITY_UNVERIFIED` | 常量与矩阵断言 | 显式未验证 | 同根 IR 多重性输入不可构造 |
| AUTH ND-11/C-A（继承） | THREE_SCOPES_SEPARATED | version-wire-binding.draft.json | `WIRE_BINDING_CANDIDATES`、`reject_sixteenth_envelope_field`（LEV-007） | WL 语料 + 15 字段断言 | 候选，WIRE_LOCATION_UNDECIDED | Manifest AFIDL、兼容矩阵 |
| v6 §24.3/24.4（§9） | 无新授权 | baseline-replay.draft.json | `EpochVersionBinding`、`simulate_migration`（LEV-010/012）、`simulate_owner_takeover`（LEV-011） | migration/takeover/mismatch 测试 | MODEL_VERIFIED | Durable Backend、MigrationApplied payload |
| 任务 §10 恢复边界 | 无 | baseline-replay.draft.json | `RECOVERY_SCENARIOS` R1-R10、`RecoveryVerdict` | R1-R10 表测试 | INVARIANT_VERIFIED | 非 DURABLE_VERIFIED |
| v6 §24.18/19（§9.3/§10） | 无 | baseline-replay.draft.json | `P17_CROSS_CONTRACT_CHECKS`（15 PASS + CC17-05 BLOCKED） | 单阻断断言 | 类型化阻断 | RunManifest/EpochManifest AFIDL |
| ND-03/C-B（继承，§11） | 维持 P15 授权 | 复用 P15 信封矩阵 | `CANDIDATE_FORGERY_SCENARIOS`（LEV-013）、CF-01..08 | 伪造 8 场景测试 | 内部合同安全模型 | 非认证后 wire 接收路径 |
| 任务 §12 ND-06 审查 | 无 RATIFIED | eventkey-review.draft.json | `verify_eventkey_review`（LEV-014）、9 幂等不变量 | EK-01..07 + 排除集测试 | 候选边界可执行 | ND-03 闭包、ND-10 OPEN |
| P10/P3 发布门（§13/§16-F） | 无授权变化 | 九门禁 | `validate_lockgraph_preflight` LEV-015/016 | 成熟度/投影/篡改测试 | **RELEASE_BLOCKED 不变** | C-4/NAMING-1/P3 blocker |

### 21.1 P17 稳定错误码（LEV-001..016）

LEV-001 入口来源不明；002 非法直接输入；003 Edge Identity 不完整；004 归一化掩盖冲突；005 模拟 digest 冒充实际；
006 补丁未授权应用；007 wire location 未决却声称已定；008 三层版本混用；009 baseline/binding 不匹配；
010 replay 查询 mutable latest；011 takeover 改写版本；012 migration 版本归属错误；013 candidate 伪造版本权威；
014 EventKey 污染；015 未授权 RATIFIED/ABI/Golden 声称（含 oracle provenance/篡改）；016 发布门错误开放。
负例在 `tests/lockgraph_preflight.rs` 与 `af-compiler/tests/lockgraph_direct_input.rs` 断言具体码。

### 21.2 P17 明确未达成的状态词

- 无 RATIFIED、无正式 AFIDL/ABI 编号（74/531/775 不变）、无新增 digest domain（14）、词汇不变（13/22/11/5）；
- P3 生产身份算法零修改（`LockGraph::build`、`plan_core_payload`、`SubflowIrUniverse::insert` 原样；git diff 仅测试与 af-spec 草案）；
- P14/P15/P16 投影字节零漂移（九门禁证明）；真实 digest hex 不进 spec 侧 draft/golden；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RELEASE_BLOCKED；
- registry、`spec/idl`、staging、portable/P2 golden、Analysis8 零修改；补丁应用、wire location 裁定、ND-04/05/07/08/10 仍待人工裁定。

## 22. Audit / Incident / Security Evidence Plane（P18 追踪，2026-11-06）

> 依据：P18 任务 §0–§23；v6 §22.10–22.12、§22.14、§24.6、§24.13、§24.15–16、§24.18–20、§24.22–23、§25.6、§25.8；P5/P8/P9/P10–P17 成果。
> 实现载体：新内部 crate `af-audit-runtime`（仅依赖 af-core + sha2/hex；模块 evidence/stream/integrity/segment/recorder/repair/incident/projection/invariants/fault_injection；
> 10 个集成测试文件共 65 测试）；`af-spec` 新增 `runtime_audit_evidence.rs`（AUV-001..020、八投影、oracle runner、主校验器）与第十个 spec-check 子命令 `audit-evidence`；
> `tools/audit-integrity-oracle.py` 独立 Python 生成器（stdlib，44 case，实验 A-G）。制品位于未注册
> `docs/implementation/drafts/runtime-audit-evidence/`（8 份投影 + 1 份 Python 语料 + README）。
> 行格式：`source → authority plane → code → test → evidence → status → blocker`。

| source | authority plane | code | test | evidence | status | blocker |
|---|---|---|---|---|---|---|
| v6 §24.20 Primary Evidence（§4） | AUTHORIZATION/EXECUTION_SECURITY/COORDINATION/ACCOUNTING | `EVIDENCE_SOURCE_INVENTORY`（12 属性）、`PrimaryEvidenceRef`（AUV-002/006） | evidence_boundary 8 测试 | 11 行清单，RunAdmissionRecord 缺源 | INTERNAL 模型；1 缺源 0 durable 声称 | RunAdmissionRecord 机器合同 |
| v6 §24.20 AuditStream（§5） | 独立 Audit 平面 | `AuditStreamKey`、`AuditSeq`、CAS append、幂等（AUV-004/005） | audit_stream 8 测试 | per-stream seq、无全局序 | 内部模型可执行 | stream 正式 AFIDL |
| v6 §24.20 Hash Chain（§6） | 完整性（非权威 truth） | `DraftAuditDigest`、长度前缀分帧、`verify_chain`（AUV-005/006/007/008） | integrity_chain 10 测试 | 六类篡改检测 + 可信 head 边界 | INTEGRITY_INVARIANT_VERIFIED | 无 anchor 时整链重写不可检测 |
| v6 §24.20 Sealed Segment（§7） | 完整性 | `merkle_root`、`MerkleProofCandidate`、`SegmentSealCandidate`（AUV-009/010） | segment_seal 6 测试 | 奇数叶提升、proof 验证 | DRAFT 算法固定 | 签名/外部 anchor 未实现 |
| v6 §24.20 两类写路径（§9） | EXECUTION_SECURITY | `AuditRecorder`、`PreActionRequest`、CrashPoint（AUV-011/012） | recorder_gate 8 测试 | fail-closed、counter=0、ACK 丢失幂等 | 模型验证；TEST_ONLY witness | 生产 Durable Recorder |
| v6 §24.20 Repair/Correction/Legal Hold（§10–12） | 独立 Compliance 权威 | `execute_repair`、`append_correction`、`LegalHoldAuthorityCandidate`（AUV-013/014/015） | repair_retention 5 测试 | append-only 修复、hold 阻断 cleanup | 结构不变量可执行 | Hold 正式 authority schema |
| v6 §22.12/§24.15 Incident（§13） | 异常真相平面 | `RuntimeIncidentKind`（10）、六平面、`IncidentRecord`（AUV-016/017） | incident_classification 6 测试 | 不合成业务 failure、不改 reducer | 分类模型 | Incident wire schema |
| P8/P9 跨模块（§14） | 跨平面对齐 | 真实 P8/P9 类型 dev-dependency 集成 | cross_plane 5 测试 | 四链路 + 类型级 seq 隔离 | BOUNDARY_TESTED | 无生产端到端 |
| §16 故障矩阵 | 完整性/运维 | `FAULT_MATRIX` F01-F18（九属性） | crash_matrix 3 测试 | 18 行全映射真实测试 | 确定性注入 | 非生产灾难恢复认证 |
| §15 独立 Oracle | 参考预言 | `run_audit_integrity_oracle`（AUV-018） | audit_evidence 20 测试、44/44 verdict | 独立 stdlib 重推 | REFERENCE_ORACLE_VERIFIED | freeze 全 BLOCKED |
| P10/P3 发布门（§17.3） | 无授权变化 | 十门禁、`validate_audit_evidence` AUV-019/020 | 成熟度/投影/篡改测试 | **RELEASE_BLOCKED 不变** | 无提升 | C-4/NAMING-1/P3 blocker |

### 22.1 P18 稳定错误码（AUV-001..020）

AUV-001 Audit 冒充 Journal；002 Audit 冒充 Primary Evidence；003 AuditSeq/JournalSeq 混用；004 跨 stream sequence；005 审计链断裂；
006 hash 材料不一致；007 未授权 digest domain；008 无 anchor 的完整性夸大；009 segment range 不连续；010 Merkle root/proof 错误；
011 recorder 不可用仍执行受保护动作；012 policy denial 误判为 unavailable；013 repair 伪造 primary evidence；014 correction 修改旧记录；
015 legal hold 被绕过；016 incident 转为 workflow failure；017 audit 驱动 reducer；018 provenance/golden 篡改；019 未授权 ABI/registry 变更；020 发布门错误开放。

### 22.2 P18 明确未达成的状态词

- 无 RATIFIED、无正式 AFIDL/ABI 编号（74/531/775 不变）、无新增 digest domain（14）、词汇不变（13/22/11/5）；
- 无 AUDIT_WIRE_FROZEN/DURABLE_AUDIT_VERIFIED/DISTRIBUTED_AUDIT_VERIFIED/EXTERNAL_ANCHOR_VERIFIED/PRODUCTION_AUDIT_VERIFIED 声称；
- Canonical Journal、Reducer、P3 生产身份算法、P17 补丁（applied=false）与全部既有投影零修改（十门禁证明）；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RELEASE_BLOCKED；新增 crate 仅最小 Cargo.toml 成员变更，无外部新依赖版本。

## 23. Audit Authority Hardening / Crash-Safety Preflight（P19 追踪，2026-11-06）

> 依据：P19 任务 §0–§22；v6 §22.10/22.12/22.14、§24.6、§24.13、§24.15/16、§24.18–20、§24.22–23、§25.6/25.8；P17/P18 成果。
> 实现载体：`af-audit-runtime` 新增模块 resolver/trust/action/hardening（AHV-001..021），fault_injection 改为 `#[cfg(test)]` 私有、
> stream 新增纯验证器 `verify_record_material`；`af-spec` 新增 `runtime_audit_hardening.rs` 与第十一个 spec-check 子命令 `audit-hardening`；
> `tools/audit-hardening-oracle.py`（stdlib，36 case，实验 A-G）；`tools/release-probe/` 独立编译探针。制品位于未注册
> `docs/implementation/drafts/runtime-audit-hardening/`（8 投影 + 1 Python 语料 + README），含 previous_draft 溯源 P18。
> 行格式：`source → existing implementation → security gap → P19 code → test → evidence → status → blocker`。

| source | existing implementation | security gap | P19 code | test | evidence | status | blocker |
|---|---|---|---|---|---|---|---|
| v6 §24.20 release 依赖面（§3） | P18 `pub mod fault_injection` + doc(hidden) 可变访问器 | doc(hidden) 非隔离，release 可命名 | `#[cfg(test)] mod`、`records_mut_internal` test-gated、纯验证器策略 B | integrity_chain 11、release_surface、3 compile_fail doctest、release-probe | E0603/E0624/E0599/E0605 实测 | AUDIT_API_ISOLATION_VERIFIED | 无（内部 crate） |
| v6 §24.20/§24.16 权威（§4/§5） | P18 PrimaryEvidenceRef 自证 digest | 自洽不证明权威对象存在 | `SnapshotEvidenceResolver` 四级状态、AuthoritySnapshot、context 绑定（AHV-003..007） | evidence_resolver 9、RES-01..06 | 自证最高仅 DIGEST_SELF_CONSISTENT | PRIMARY_EVIDENCE_RESOLUTION_MODEL_VERIFIED | 跨进程 Authority Store |
| v6 §24.13 动作安全（§6/§7） | P18 recorder 仅审计提交幂等 | 审计幂等被等同动作幂等；UNKNOWN 可重试 | `ProtectedActionMachine`、双 identity、12 状态、DualGateVerdict（AHV-008..011） | action_machine 6、ACT-01..05 | MODEL_ACTION_DEDUPLICATION_VERIFIED；外部 exactly-once 不可达 | ACTION_CRASH_SAFETY_MODEL_VERIFIED | 真实外部 Provider |
| v6 §24.20 可信 head（§8） | P18 字符串 label 锚点 | 任意 label 提升信任 | `TrustedHeadReference` 独立 expected head；authenticated/external 构造器恒 AHV-013 | trusted_head 6、HEAD-01..05 | TEST_REFERENCE_HEAD_VERIFIED | 内部参考级 | 密码学信任根/外部 anchor |
| v6 §24.20 Legal Hold（§10） | P18 字符串前缀授权 | 调用者可自造 authority | `HoldAuthorityCredential` 七字段 + `LegalHoldAuthorityResolver`（AUV-015/AHV-015） | repair_retention 6、HOLD-01..03 | 未注册/跨 scope 凭据拒绝 | AUDIT_AUTHORITY_BOUNDARY_TESTED | Hold 正式 Schema |
| v6 §24.20 Repair（§11） | P18 append-only repair | 自洽 ref 可间接造权威事实 | `execute_repair` 强制 authority verdict（AHV-016） | audit_hardening 15、REP-02 | 低等级 verdict 被拒 | 边界已测 | 权威证据来源 |
| v6 §22.12/§24.15 Incident（§12） | P18 sufficient 布尔 | 合法 digest 可能被当根因确认 | IncidentCauseLevel 三级 + `verify_cause`（AHV-016） | incident_classification 7、INC-01..05 | 默认 UNVERIFIED | 模型验证 | Incident Wire Schema |
| §14 故障矩阵 | P18 F01-F18 | 硬化新攻击面 | P19-F01..F16（11 属性，test+oracle 双映射） | crash_matrix + 全量 oracle | 16 行全映射真实测试 | 确定性注入验证 | 非生产灾难恢复认证 |
| §15 独立 Oracle | P18 44-case oracle | 硬化规则无独立预期 | audit-hardening-oracle 36 case（A-G），全 BLOCKED | audit_hardening oracle 36/36 + 四类篡改负例（AHV-020） | stdlib 独立重推 | REFERENCE_ORACLE_VERIFIED | freeze 全 BLOCKED |
| §17 发布门 | 10 门禁 | 硬化不得提升成熟度 | 第 11 门禁 audit-hardening；8 投影字节钉死 | 11 门禁全 EXIT=0 | RELEASE_BLOCKED 保持 | 无提升 | C-4/NAMING-1/P3 blocker |

### 23.1 P19 稳定错误码（AHV-001..021）

AHV-001 release 可达 fault hook；002 公开可变历史；003 EvidenceRef 无权威对象；004 authority source 不匹配；005 权威 digest 不匹配；
006 run/epoch/scope 绑定错误；007 stale snapshot；008 两类幂等混用；009 UNKNOWN 自动重试；010 recorder 离线仍启动动作；
011 TEST_ONLY witness 冒充 durable；012 锚点缺独立 expected head；013 自检冒充 authenticated head；014 segment proof 不完整；
015 Legal Hold 字符串冒充；016 repair 伪造证据；017 correction 改写历史；018 incident 冒充 workflow failure；019 audit 进入 reducer；
020 未授权 RATIFIED/ABI/golden；021 发布门错误开放。

### 23.2 P19 明确未达成与历史保持

- 无 PRODUCTION_AUTHORITY_VERIFIED/EXTERNAL_EXACTLY_ONCE_VERIFIED/REAL_DURABLE_AUDIT_VERIFIED/CRYPTOGRAPHIC_ANCHOR_VERIFIED/PRODUCTION_AUDIT_COMPLIANCE_VERIFIED/RUNTIME_WIRE_FROZEN 声称；
- 正式 AFIDL/ABI、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 生产身份算法零修改；
- P18 八投影与 audit-evidence 门禁、P17 PATCH_PARTIAL/WIRE_LOCATION_UNDECIDED/CC17-05/隔离因果全部保持；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；仅内部实现/最小 Cargo 变更，无外部新依赖。

## 24. Authority Proof Binding / Audit Commit Witness / Crash-Safety Admission（P20 追踪，2026-11-06）

> 依据：P20 任务 §0–§22；v6 §22.10/22.12、§24.13/24.15/24.16/24.20；P17/P18/P19 成果。
> 实现载体：`af-audit-runtime` 新增模块 binding（PBV-001..021）、witness、gate、recovery（C1-C16、P20-F01..F16），
> repair/incident/trust 增量增加操作绑定证明；`af-spec` 新增 `runtime_audit_proof_binding.rs` 与第十二个 spec-check 子命令
> `audit-proof-binding`；`tools/audit-proof-binding-oracle.py`（stdlib，68 case，实验 A-H）；release probe 扩展至 12 项负向探针。
> 制品位于未注册 `docs/implementation/drafts/runtime-audit-proof-binding/`（8 投影 + 1 Python 语料 + README），含 previous_draft 溯源 P19。
> 行格式：`source → existing implementation → security gap → P20 code → test → evidence → status → blocker`。

| source | existing implementation | security gap | P20 code | test | evidence | status | blocker |
|---|---|---|---|---|---|---|---|
| v6 §24.20 操作授权（§3/§4） | P19 证据解析只到 context 级别 | 找到对象≠授权当前动作（INV-P20-01） | `OperationAuthorizationLevel` 四级、密封 `ActionBoundAuthorityProof`、issuer 唯一签发、replay/revalidate（PBV-001..007） | proof_binding 17、AUTH-01..12 | 仅 ACTION_AUTHORIZATION_VERIFIED 可放行；跨 action/run/epoch/scope/intent/fence 独立诊断 | AUTHORITY_PROOF_BINDING_MODEL_VERIFIED | 跨进程 Authority Store/线性化 |
| v6 §24.20 提交状态（§5） | P19 DurableWitness 仅模型日志 | recorder 可用被等同提交；模型提交被等同 durable（INV-P20-02） | 五级 `CommitStatusLevel`、`TestCommitAuthority` 可查询 fact、密封 `AuditCommitWitness`（PBV-008..013） | commit_witness 14、WIT-01..10 | 生产级无构造器，PBV-013 恒定；13 项 verify 规则 | AUDIT_COMMIT_WITNESS_MODEL_VERIFIED | 真实 Durable Backend |
| v6 §24.13 动作准入（§6） | P19 DualGateVerdict 布尔门禁 | 缺动作级诊断与零计数保证 | `ActionStartGate` 双证明、`GateRejection` 家族区分、ProofUseRegistry（PBV-014/015，AUV-011/012） | action_gate 13、GATE-01..12 | 全部拒绝路径 admitted_count=0；primary/durable 两写路径分流 | ACTION_START_GATE_MODEL_VERIFIED | 生产 durable 准入 |
| v6 §24.15 崩溃恢复（§7） | P19 动作机 12 状态 | ACK 丢失/接管/要求变化缺确定性恢复规则 | C1-C16 `CrashFaultPoint`、`evaluate_recovery`、P20-F01..F16（11 属性） | crash_recovery 8、CRASH-01..11 | 16 点全映射；UNKNOWN 不推断 NOT_APPLIED（INV-P20-04） | CRASH_RECOVERY_INVARIANT_VERIFIED | 持久执行状态合同 |
| v6 §24.20 证据上下文（§8） | P18 12 属性 source inventory | 动作准入缺 run/epoch/fence/intent 绑定视图 | `EVIDENCE_CONTEXT_MATRIX` 11 行 × 13 属性，BLOCKED 单元显式 | evidence_context 7、CTX-01..05 | 真实 P8/P9 类型名；RunAdmission 保持 INELIGIBLE | 模型验证 | 正式 Run Admission 合同 |
| v6 §24.20 信任边界（§10） | P19 TrustedHeadReference | head 引用可能被当作动作提交证明 | `check_current`/`verify_stream_at` 生命周期；head↔witness 互换拒绝 PBV-019 | proof_trust 5、TRUST-01..05 | 五级 head 保证顶层两级仍不可达 | 内部参考级 | 密码学信任根/外部 anchor |
| v6 §24.20 Hold/Correction/Incident（§11） | P19 credential/verdict 通用授权 | place/release 不互斥；correction 字符串授权；incident 通用 verdict | `HoldOperationProof`、`CorrectionAuthority`、`IncidentCauseBinding`（PBV-016..018） | hold_incident_binding 7、HOLD-01..06 | 操作/hold/stream/seq/incident 身份全绑定 | 边界已测 | Hold/Incident 正式 Schema |
| §13 跨契约检查 / §15 独立 Oracle | P19 36-case oracle | P20 20 条跨契约规则无独立预期 | audit-proof-binding 68 case（A-H），全 BLOCKED；6 类篡改负例（PBV-020） | audit_proof_binding 16、oracle 68/68 | stdlib 独立重推、再生 md5 一致；provenance 非 Rust | REFERENCE_ORACLE_VERIFIED | freeze 全 BLOCKED |
| §12/§20 release 隔离 | P19 4 项负向探针 | 密封 proof/witness 伪造路径需编译期证据 | denied 探针扩至 12 项；verify.sh 逐条断言 E0603/E0433/E0599/E0605/E0616/E0596/E0308 | release-probe verify.sh | allowed 构建；环境性错误 E0432 显式拒收 | RELEASE_PROOF_API_ISOLATION_VERIFIED | 无（内部 crate） |
| §22 发布门 | 11 门禁 | P20 不得提升成熟度 | 第 12 门禁 audit-proof-binding；8 投影字节钉死 | 12 门禁全 EXIT=0 | RELEASE_BLOCKED 保持；RATIFIED 等全 0 | 无提升 | C-4/NAMING-1/P3 blocker |

### 24.1 P20 稳定错误码（PBV-001..021）

PBV-001 proof 无来源权威；002 不受限/伪造 proof 构造；003 proof 跨 action；004 proof 跨 run/epoch；005 proof 跨 scope/intent；
006 权威 revision 过期/吊销；007 stale fence；008 commit witness 缺失；009 witness stream/seq/digest/generation 不匹配；
010 witness 跨 action/intent/run；011 recorder 可用/append 冒充提交；012 模型提交冒充 durable；013 test witness 冒充生产；
014 UNKNOWN 自动重试；015 冲突红投递；016 hold proof 跨操作；017 correction proof 跨 stream；018 incident cause proof 不匹配；
019 trusted head 冒充 commit witness；020 provenance/golden 篡改；021 发布门错误开放。

### 24.2 P20 明确未达成与历史保持

- 无 PRODUCTION_DURABLE_COMMIT_VERIFIED/PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED/EXTERNAL_EXACTLY_ONCE_VERIFIED/CRYPTOGRAPHIC_ANCHOR_VERIFIED/PRODUCTION_SECURITY_CONFORMANCE_VERIFIED/RUNTIME_WIRE_FROZEN 声称；
- 正式 AFIDL/ABI、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 生产身份算法零修改；
- P18 八投影、P19 九投影与各自门禁全部保持；P18 F01-F18、P19 P19-F01..F16 矩阵零碰撞，P20 仅追加 P20-F01..F16；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；测试 1371 → 1461（结果行 170 → 178），无外部新依赖。

## 25. Mandatory Security Gate / Pre-commit Binding / Crash-Safe Admission（P21 追踪，2026-11-06）

> 依据：P21 任务 §0–§22；v6 §22.10/22.12/22.14、§24.13/24.15/24.16/24.18/24.19/24.20、§25.6/25.8；P17–P20 成果。
> 实现载体：`af-audit-runtime` 新增 admission（MGV-001..021、密封 permit、MandatoryActionGate、CAS ActionTransitionStore）、
> precommit（PreCommitActionBinding、承诺进入 record digest）、atomicity（C01-C18、16 威胁、durable preflight）；
> witness 增加 bound 签发/验证；action/recorder/incident/repair legacy 收紧；`af-spec` 新增
> `runtime_mandatory_security_gate/` 与第十三个 spec-check 子命令 `mandatory-security-gate`；
> `tools/mandatory-security-gate-oracle.py`（stdlib，70 case，A-H）；release probe 扩至 14 项编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-mandatory-security-gate/`（8 投影 + 语料 + README），previous_draft 溯源 P20。
> 行格式：`source → prior gap → implementation → test → actual evidence → limitation → blocker`。

| source | prior gap | implementation | test | actual evidence | limitation | blocker |
|---|---|---|---|---|---|---|
| v6 §24.20 唯一准入（§3/§4） | request_start/pre_action_durable 无 permit 可推进计数 | request_start_with_permit、pre_action_durable_permitted、密封 ActionAdmissionPermit | mandatory_gate 7、action_machine 6、probe E0599/E0616/E0308 | 唯一 permit 源；release 清单零 UNVERIFIED | 私有字段不防进程内内存篡改 | 跨进程权威存储 |
| v6 §24.20 提交前绑定（§6/§7） | P20 witness 在提交后附加 action 上下文 | PreCommitActionBinding 承诺经 idempotency key 进入既有 record digest；issue_bound_test_witness 三方核对 | precommit_binding 9、PRE-01..10 | MGV-007 覆盖 action/intent/run/epoch/revision 重绑定 | 仅模型内承诺，无持久事务 | Durable Backend |
| v6 §24.19 崩溃转移（§8/§10，INV-P21-03） | proof 消费与准入存在独立窗口 | 单 &mut 边界内 registry+CAS 同突变；8 态转移链；C01-C18 纯函数恢复 | admission_atomicity 10、CRH-01..12 | 18 故障点确定性分类，UNKNOWN 不推断 NOT_APPLIED | 仅 SINGLE_PROCESS_MODEL_ATOMICITY | 跨进程/外部 exactly-once |
| v6 §24.16/24.18 owner/fence（§13 P9） | 旧 owner 可能沿用许可 | permit/witness 绑定 owner generation；C12/C13/C18 强制重验 | OWN-01..06、cross_plane | MGV-011 阻断 stale owner；takeover 不清 UNKNOWN | 持久 fence store 为候选 | 正式 fence 机器合同 |
| v6 §22.12/24.15 legacy 权威（§12） | 字符串/通用 verdict 可作授权 | verify_cause 恒 MGV-016；hold 内部走 operation proof；correction 结构化授权 | hold_incident_binding、LEG-01..08 | MGV-015/016/017 + PBV-016 分层 | repair 仍为 verdict 守卫（不启动动作） | Hold/Incident Wire Schema |
| §11 durable 前置 | 跨进程持久化要求无机器合同 | 15 字段三态候选、D-A/D-B/D-C 方案、十问结论 | durable_preflight_*、GOV 组 | BLOCKED_MISSING_MACHINE_CONTRACT 显式标注 | 无真实存储/Provider 合同 | 受限 Durable 原型授权 |
| §17 威胁模型 | 攻击面与残余风险未系统化 | P21-T01..T16（10 属性） | admission_atomicity::threat_matrix | 16 行全 MODEL_VERIFIED，残余风险逐行记录 | 进程内任意代码执行不可防 | 生产威胁建模评审 |
| §15 独立 Oracle | P21 规则无独立预期 | mandatory-security-gate 70 case（A-H）全 BLOCKED + 6 篡改负例（MGV-020） | mandatory_security_gate 13、oracle 70/70 | stdlib 独立重推、再生 md5 一致、provenance 非 Rust | freeze 全 BLOCKED | 正式 Normative Source |
| §22 发布门 | 12 门禁 | 第 13 门禁；8 投影字节钉死 | 13 门禁全 EXIT=0 | RELEASE_BLOCKED；RATIFIED 等全 0 | guardian/cgroup 未运行 | C-4/NAMING-1/P3 blocker |

### 25.1 P21 稳定错误码（MGV-001..021）

MGV-001 legacy 启动旁路；002 未授权准入；003 permit 伪造；004 permit 跨 action；005 permit 双消费；006 预提交绑定不完整；
007 提交后重绑定；008 commit/witness 不一致；009 消费/准入不一致（CAS 冲突）；010 准入/状态机不一致；011 stale owner/fence；
012 UNKNOWN 自动重试；013 commit ACK 丢失误判；014 不可信恢复状态；015 legacy correction 旁路；016 legacy incident 旁路；
017 legacy hold 旁路；018 test commit 冒充生产；019 模型原子性冒充 durable；020 未授权成熟度声称；021 发布门错误开放。

### 25.2 P21 明确未达成与历史保持

- 无 PRODUCTION_DURABLE_ATOMICITY_VERIFIED/PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED/EXTERNAL_EXACTLY_ONCE_VERIFIED/CRYPTOGRAPHIC_ANCHOR_VERIFIED/PRODUCTION_SECURITY_CONFORMANCE_VERIFIED/RUNTIME_WIRE_FROZEN 声称；
- AFIDL/ABI、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 算法零修改；P17 patch 仍 applied=false；
- P18 F01-F18、P19 P19-F01..F16、P20 P20-F01..F16 与各自投影/门禁零改动；P21 仅追加 P21-C01..C18、P21-T01..T16、MGV 词汇；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；测试 1461 → 1505（结果行 178 → 182），无外部新依赖。

## 26. Commitment Integrity / Permit Consumption Closure / Durable Boundary（P22 追踪，2026-11-06）

> 依据：P22 任务 §0–§24；v6 §22.10/22.12/22.14、§24.13/24.15/24.16/24.18/24.19/24.20、§24.22/24.23；P17–P21 成果。
> 实现载体：`af-audit-runtime` 新增 cpc（CPC-001..023）、closure（四平面事实、ACK 六类、P22-C01..C24、D-A/D-B/D-C 模拟、P22-T01..T20、ConsumptionLedger）；
> precommit 升级 full-width V2 承诺；admission 增加 AdmissionStoreIdentity 与 store-scoped 消费；repair 关闭 legacy correction 旁路；
> `af-spec` 新增 `runtime_commitment_permit_closure/` 与第十四 spec-check 子命令 `commitment-permit-closure`；
> `tools/commitment-permit-closure-oracle.py`（stdlib，74 case，A-H）；release probe 扩至 15 编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-commitment-permit-closure/`（8 投影 + 语料 + README），previous_draft 溯源 P21。
> 行格式：`source → previous gap → P22 implementation → test → evidence level → limitation → blocker`。

| source | previous gap | P22 implementation | test | evidence level | limitation | blocker |
|---|---|---|---|---|---|---|
| v6 §24.20 完整承诺（§3，INV-P22-01） | P21 commitment16 仅 64 位 | bound-v2 内嵌完整 64 hex；legacy key V2 gate 拒绝（CPC-001/003） | precommit_binding 13、CMT-01..08 | MODEL_VERIFIED | 不宣称密码学无碰撞 | 正式 digest 合同 |
| v6 §24.18 store 作用域（§6，INV-P22-02） | permit 无 store 身份 | AdmissionStoreIdentity + foreign-store CPC-006 + 双消费 CPC-007 | store_scoped_permit 7、PER-01..10 | MODEL_VERIFIED | 跨进程单次使用未验证 | durable 消费台账 |
| v6 §22.14 结构化权威（§8-10，INV-P22-03） | correction 字符串可追加 | append_correction 恒定失败；四类权威矩阵 | closure_recovery、LEG-01..10 | MODEL_VERIFIED | repair 操作绑定待细化 | Hold/Incident Wire Schema |
| v6 §24.19 恢复事实（§11，INV-P22-04） | C07 把 audit commit 当 start | 四平面 16 状态 + ACK 六类 + C07 精化 | REC-01..10、RecoveryFacts 守卫 | MODEL_VERIFIED | 跨平面关联需持久化 | 持久恢复合同 |
| §12 durable 边界（INV-P22-05） | 三方案无实验对比 | D-A/D-B/D-C 内存模拟，72 outcome，非原子窗口显式 | DUR-01..10、simulation matrix | MODEL_VERIFIED | 非真实分布式事务 | 受限 Durable 原型授权 |
| §13 P22-C01..C24 | 故障窗口未独立编号 | 24 故障 × 稳定 CPC 诊断，确定性注入 | closure_recovery 故障矩阵测试 | MODEL_VERIFIED | 仅进程内故障语义 | 跨进程故障模型 |
| §15 独立 Oracle | P22 规则无独立预期 | 74 case 全 BLOCKED + 6 篡改负例（CPC-021） | commitment_permit_closure 12、oracle 74/74 | MODEL_VERIFIED | freeze 全 BLOCKED | Normative Source |
| §14 发布门 | 13 门禁 | 第十四门禁；8 投影字节钉死 | 14 门禁全 EXIT=0 | MODEL_VERIFIED | guardian/cgroup 未运行 | C-4/NAMING-1/P3 blocker |

### 26.1 P22 稳定错误码（CPC-001..023）

CPC-001 截断承诺；002 编码歧义；003 旧承诺冒充 V2；004 提交后重绑定；005 无提交材料的 witness；
006 foreign store permit；007 permit 双消费；008 消费台账不一致；009 gate/recorder 不一致；010 gate/machine 不一致；
011 stale fence；012 legacy correction 旁路；013 hold 自证；014 incident 通用 verdict；015 repair 缺上下文授权；
016 audit/start 混淆；017 ACK 类型混淆；018 UNKNOWN 降级；019 split-store 原子性夸大；020 model 冒充生产；
021 oracle provenance 非法；022 未授权成熟度声称；023 发布门错误开放。

### 26.2 P22 明确未达成与历史保持

- 无 PRODUCTION_DURABLE_ATOMICITY_VERIFIED/DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED/EXTERNAL_EXACTLY_ONCE_VERIFIED 等七项禁止声称；
- AFIDL/ABI、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 算法零修改；P17 patch 仍 applied=false；
- P18 F01-F18、P19 P19-F/T、P20 P20-F、P21 C01-C18/T01-T16 与全部历史投影/门禁零改动；P22 仅追加 P22-C/T/CPC 空间；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；测试 1505 → 1541（结果行 182 → 185），无外部新依赖。

## 27. Store Authority Provenance / Durable Transaction Decision（P23 追踪，2026-11-07）

> 依据：P23 任务 §0–§24；v6 §24.13/24.16/24.18/24.19/24.20、§24.22/24.23、§25.6；P17–P22 成果。
> 实现载体：`af-audit-runtime` 新增 sav（SAV-001..024）、store_authority（四级信任/StoreGeneration/生命周期/TestStoreAuthorityRegistry）、
> repair_authority（密封 RepairAuthorityProof + 旧 execute_repair 闭包）、commitment_canonical（严格 K-B 解析）、
> durable_decision（14 维矩阵/条件 D-A/Prototype 合同）；`af-spec` 新增 `runtime_store_authority_preflight/` 与第十五 spec-check 子命令；
> `tools/store-authority-durable-decision-oracle.py`（stdlib，74 case，A–I）；release probe 扩至 19 编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-store-authority-durable-preflight/`（8 投影 + 语料 + README），previous_draft 溯源 P22。
> 行格式：`source → previous gap → P23 implementation → test → evidence level → limitation → blocker`。

| source | previous gap | P23 implementation | test | evidence level | limitation | blocker |
|---|---|---|---|---|---|---|
| v6 §25.6 权威平面（§3-5，INV-P23-01/02） | label 可自证、同 label 共享权威 | 物理实例身份 + 四级信任 + generation fence + test registry | store_authority_provenance 8、SID-01..10 | MODEL_VERIFIED | 生产 store 权威无信任根 | 跨进程 Authority Store |
| v6 §24.20 repair（§7，INV-P23-03） | 通用 verdict 可 repair 无关 stream | RepairOperationContext/Proof + execute_repair_authorized；旧入口恒定 SAV-010 | repair_retention 8、REP-01..10 | MODEL_VERIFIED | 操作上下文部分字段为 draft 来源 | 正式 repair 机器合同 |
| v6 §24.20 hold 独立权威（§8） | 自注册 credential 信任来源不明 | Trust Origin 四级 + TEST_ONLY 隔离（SAV-014/015） | HOLD-01..06、既有 hold 测试 | MODEL_VERIFIED | 生产 hold BLOCKED | 跨进程权威来源 |
| v6 §24.20 承诺规范化（§10，INV-P23-04） | V2 key 仅前缀分类、无严格解析 | parse_bound_v2_key K-B 严格规则 + 三态分类 | commitment_canonicalization 11、CAN-01..10 | MODEL_VERIFIED | 不宣称哈希无碰撞 | 正式编码规范 |
| v6 §24.19 恢复（§11-12） | D-A/B/C 仅模拟无比较 | 14 维矩阵 + 72 统一场景 + 条件 D-A + Prototype 15 字段合同 | durable_decision 9、DA/DB/DC/GOV 组 | MODEL_VERIFIED | 非真实分布式事务 | Provider Idempotency、durable ACK |
| §15 独立 Oracle（INV-P23-05） | P23 规则无独立预期 | 74 case 全 BLOCKED + 6 篡改负例（SAV-022） | store_authority_preflight 11、oracle 74/74 | MODEL_VERIFIED | freeze 全 BLOCKED | Normative Source |
| §14 发布门 | 14 门禁 | 第十五门禁；8 投影字节钉死；probe 19 负例 | 15 门禁全 EXIT=0 | MODEL_VERIFIED | guardian/cgroup 未运行 | C-4/NAMING-1/P3 blocker |

### 27.1 P23 稳定错误码（SAV-001..024）

SAV-001 label 冒充权威；002 重复逻辑 store；003 foreign store permit；004 stale generation；005 ledger owner 不匹配；
006 ledger 丢失 fail-closed；007 stale fence；008 permit 双消费；009 consumption/transition 不一致；010 repair proof 缺失；
011 repair 跨操作；012 repair evidence/stream 不匹配；013 repair revision 过期；014 hold 自注册越权；015 hold 跨 scope；
016 commitment 非规范编码；017 unknown commitment version；018 legacy commitment 授权；019 durable 过度声称；
020 provider idempotency 缺失；021 条件决策缺证据；022 oracle provenance 非法；023 未授权成熟度声称；024 发布门错误开放。

### 27.2 P23 明确未达成与历史保持

- 无 PRODUCTION_STORE_AUTHORITY_VERIFIED/DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED/PRODUCTION_DURABLE_ATOMICITY_VERIFIED 等九项禁止声称；
- AFIDL/ABI、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 算法零修改；P17 patch 仍 applied=false；
- P18–P22 全部历史投影/门禁/矩阵零改动；P23 仅追加 SAV/P23 新空间；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；测试 1541 → 1582（结果行 185 → 189），无外部新依赖。

## 28. Authority Enforcement / Repair Issuer Provenance / D-A Model Transaction（P24 追踪，2026-11-07）

> 依据：P24 任务 §0–§25；v6 §22.10、§24.13、§24.16、§24.18–24.20、§24.22/24.23、§25.6；P18–P23 成果。
> 实现载体：`af-audit-runtime` 新增 aev（AEV-001..026）、enforcement（密封 token/context/view + registry 扩展）、
> transaction（8 状态/24 TX 故障点/InMemoryTransactionBackend/outbox）、p24_matrix（16 fault/16 threat）；
> 收紧 store_authority（StoreGeneration 私有字段、current_owner）、admission（强制 store_authority 字段、未绑定 CAS 拒绝）、
> repair_authority（resolver 前置、issue_proof 闭包、单次使用登记、执行前重验）、commitment_canonical（末分隔符解析）；
> `af-spec` 新增 `runtime_authority_enforcement_transaction/` 与第十六 spec-check 子命令；
> `tools/authority-enforcement-transaction-oracle.py`（stdlib，76 case，A–I）；release probe 扩至 30 编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-authority-enforcement-transaction/`（8 投影 + 语料 + README），previous_draft 溯源 P23。
> 行格式：`source → previous gap → P24 implementation → test → evidence level → limitation → blocker`。

| source | previous gap | P24 implementation | test | evidence level | limitation | blocker |
|---|---|---|---|---|---|---|
| v6 §25.6 / INV-P24-01（§3-5） | registry 解析不强制，标签/digest 可自证 | 密封 StoreOwnershipToken/VerifiedContext，每次签发唯一 ledger owner；gate 步骤 0 强制 verify_admission；未绑定 store CAS 拒绝 | store_enforcement 10、mandatory_gate、admission_atomicity、store_scoped_permit | MODEL_VERIFIED | TEST_ONLY 信任根 | 跨进程 Authority Store |
| v6 §24.20 / INV-P24-02（§6-7） | issue_proof 仅凭自供 context | 四级签发 + SnapshotEvidenceResolver 前置；issue_proof 恒定 AEV-008；执行前 head/revision/撤销重验 + RepairProofUseRegistry | repair_issuer_provenance 12、repair_retention、audit_evidence | MODEL_VERIFIED | 快照是测试设施 | 生产权威快照合同 |
| INV-P24-03 / v6 §24.20（§8） | parser 用 split 拒绝生成器可产出的冒号 key | rsplit_once 末分隔符 + 显式 ASCII 0x21..0x7E 合法域 + 256 字节边界；不引入 V3 | commitment_compatibility 12、CAN 组 oracle | MODEL_VERIFIED | V2 域为显式收窄 | 正式编码规范 |
| INV-P24-04 / §9（oracle 独立） | P23 六处调整无原始证据 | P23-ORACLE-REVIEW-01..06 五条根因分类，统一标注 ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE；AEV-015/016 守卫 | authority_enforcement_transaction 10、oracle E 组 | MODEL_VERIFIED | 人工复核是最终独立控制 | Normative Source |
| INV-P24-05 / §10-13（D-A 原型） | 无真实事务边界，D-A 仅模拟 | InMemoryTransactionBackend 六事实原子提交（clone-and-swap）、8 状态、TX01..TX24、幂等/ACK 查询/VOLATILE_STATE_LOST | da_transaction 13、F/G 组 oracle | MODEL_VERIFIED | 纯内存、无持久化 | Durable Backend、durable ACK |
| §14 D-B/D-C 边界 | 部分提交/outbox 风险易被原子化叙事掩盖 | PARTIAL_COMMIT_DETECTED 标记、outbox provider idempotency 门（AEV-023）、非第二 journal | db_dc_compatibility 7、H 组 oracle | MODEL_VERIFIED | 外部效果不可观测 | Provider Idempotency 合同 |
| §15 P5/P8/P9 跨平面 | 新事务可能污染 journal/grant 平面 | 零新增 journal 事件/opcode；generation 与 fence 双类型；22/11/13/5 与 14 domain 不变 | cross_plane、static_surface、全量 1646 测试 | MODEL_VERIFIED | 模型内保证 | 跨进程线性化 |
| §16/§18 发布门 | 15 门禁、19 probe | 第十六门禁；8 投影字节钉死；probe 30 负例（含 E0423/E0624）；AEV-001..026 | 16 门禁全 EXIT=0、verify.sh PASS | MODEL_VERIFIED | guardian/cgroup 未运行 | C-4/NAMING-1/P3 blocker |

### 28.1 P24 稳定错误码（AEV-001..026）

AEV-001 store 权威未强制；002 同身份无所有权；003 权威来源不匹配；004 stale generation；005 ledger owner 不匹配；
006 stale fence；007 TEST_ONLY 越权；008 repair 自签发；009 repair 证据不权威；010 repair 操作不匹配；
011 执行前 proof 失效；012 commitment 解析歧义；013 round-trip 失败；014 legacy 版本升级；015 oracle 期望无依据；
016 oracle 期望 backfit；017 事务 CAS 冲突；018 事务部分状态；019 ACK 丢失误判；020 不可信事务状态；
021 UNKNOWN 自动重试；022 split commit 原子化冒称；023 provider idempotency 缺失；024 模型事务冒称 durable；
025 未授权 registry 声称；026 发布门错误开放。历史 AUV/AHV/PBV/MGV/CPC/SAV 词汇全部保留不重编号。

### 28.2 P24 明确未达成与历史保持

- 无 PRODUCTION_STORE_AUTHORITY_VERIFIED/DURABLE_BACKEND_APPROVED/RUNTIME_WIRE_FROZEN 等八项禁止声称；
- AFIDL/ABI（775）、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 算法零修改；P17 patch 仍 applied=false；
- P18–P23 全部历史投影/门禁/矩阵/oracle 语料零改动（P23 74-case md5 `a83a56ce…` 保持）；P24 仅追加 AEV/TX 新空间；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；
- 测试 1582 → 1646（+64），结果行 189 → 195，无外部新依赖；V3 length-prefixed commitment 经论证不需要、未实现。

## 29. Authority Freshness / Transactional Repair / Producer Closure / Durable Prototype（P25 追踪，2026-11-07）

> 依据：P25 任务 §0–§24；v6 §24.13/24.16/24.18/24.19/24.20、§24.22/24.23、§25.6；P18–P24 成果。
> 实现载体：`af-audit-runtime` 新增 ftv（FTV-001..026）、freshness（CommitAuthorityExpectation/Guard/Verdict、AF-01..12）、
> repair_transaction（R-A clone-and-swap、五状态、coordinator）、commitment_producer（ValidatedAppendIdentity/CanonicalBoundCommitmentKey）、
> durable_prototype（20 字段/15 答复/三档裁定）、p25_matrix（18 fault/16 threat）；store_authority 增加 authority_revision；
> transaction 提交点接入 freshness 守卫与同 id 冲突检测；`af-spec` 新增 `runtime_authority_freshness_repair_transaction/` 与第十七 spec-check 子命令；
> `tools/authority-freshness-repair-transaction-oracle.py`（stdlib，90 case，A–J）；release probe 扩至 34 编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-authority-freshness-repair-transaction/`（8 投影 + 语料 + README），previous_draft 溯源 P24。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P25 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| v6 §25.6 / INV-P25-01（§3-4） | 验证只在准入时一次，提交可用旧证明 | 提交点 CommitAuthorityGuard 重验 revision/generation/fence/ledger/CAS；registry 单调 authority_revision | authority_freshness 10、AF-01..12 | MODEL_VERIFIED | 跨进程权威合同 |
| INV-P25-02 / v6 §24.20（§5-6） | proof 消费先于 append，存在半事务 | RepairTransactionCoordinator 候选 clone-and-swap，失败丢弃；五阶段；幂等/冲突/ACK 查询 | repair_transaction 6、repair_issuer_provenance | MODEL_VERIFIED | R-B 独立所有者非原子 |
| INV-P25-03（§7） | 生产器不校验 identity，可产出 parser 拒绝的 key | ValidatedAppendIdentity/CanonicalBoundCommitmentKey 密封类型，复用单一合法域规则 | commitment_producer 7、commitment_compatibility | MODEL_VERIFIED | 正式编码规范 |
| INV-P25-04（§9） | ACK/UNKNOWN/易失丢失表达不足 | 三类恢复事实、VOLATILE_STATE_LOST、repair recovery view、FTV-014/015/020 | repair_transaction、da_transaction | MODEL_VERIFIED | durable ACK 合同 |
| INV-P25-05 / §10 | 无受限持久原型准入依据 | 20 持久字段 + 15 合同答复 + LOCAL 候选 + PARTIAL 裁定，不实施后端 | durable_prototype 5 | MODEL_VERIFIED | 真实 durable backend |
| §8 D-A 加固 | 重投递仅按 id 成功 | 同 id 冲突材料 FTV-006；freshness 可选字段接入提交点 | da_transaction 13、authority_freshness | MODEL_VERIFIED | 分布式线性化 |
| §11 D-B/D-C | 部分提交/outbox 风险 | R-B 标记保留、outbox provider 门（AEV-023）、非第二 journal | db_dc_compatibility 7 | MODEL_VERIFIED | provider idempotency |
| §14-15 独立 oracle/门禁 | P25 规则无独立预期 | 90 case 全 BLOCKED、4 类篡改负例、第十七门禁、8 投影字节钉死 | authority_freshness_repair_transaction 9 | MODEL_VERIFIED | Normative Source |
| §16 发布门 | 16 门禁/30 probe | 17 门禁全 EXIT=0；probe 34 负例（伪造 expectation/identity/canonical key/repair result） | verify.sh PASS | MODEL_VERIFIED | guardian/cgroup 未运行 |

### 29.1 P25 稳定错误码（FTV-001..026）

FTV-001 权威修订过期；002 generation 变化；003 fence 变化；004 ledger owner 变化；005 grant/policy 撤销；
006 intent 不匹配；007 CAS 冲突；008 旧 ownership token；009 已消费未提交；010 append 无消费事实；
011 repair 权威过期；012 repair head 变化；013 repair 事务冲突；014 repair ACK 未知；015 repair ledger 不可信；
016 非法 append identity；017 生产/解析域不匹配；018 非规范已提交 key；019 legacy 授权；020 durable 过度声称；
021 UNKNOWN 自动重试；022 split-store 部分提交；023 provider idempotency 缺失；024 oracle provenance 非法；
025 未授权治理变更；026 发布门错误开放。历史 AUV/AHV/PBV/MGV/CPC/SAV/AEV 词汇全部保留不重编号。

### 29.2 P25 明确未达成与历史保持

- 无 DURABLE_BACKEND_APPROVED/PRODUCTION_DURABILITY_VERIFIED 等九项禁止声称；prototype 裁定为 PROTOTYPE_CONTRACT_PARTIAL；
- AFIDL/ABI（775）、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 零修改；P17 patch 仍 applied=false；
- P18–P24 投影/门禁/矩阵/oracle 语料零改动（P23 md5 `a83a56ce…`、P24 md5 `ca8537c4…` 保持）；P25 仅追加 FTV/AF 新空间；
- FIELD_CLOSED=0、MACHINE_REGISTERED=0、CONFORMANCE_FROZEN=0、RATIFIED=0、RELEASE_BLOCKED；
- 测试 1646 → 1685（+39），结果行 195 → 200，无外部新依赖；无文件持久化、无 fsync、无网络/Provider/Signing。

## 30. Mandatory Execution Security Closure（P26 追踪，2026-11-09）

> 依据：P26 任务 §0–§16；v6 §24.13/24.16/24.18/24.19/24.20、§25.6；P18–P25 成果。
> 实现载体：`af-audit-runtime` 新增 ecv（ECV-001..024）、freshness 强制化（必填 expectation + GrantAuthorityBinding）、
> repair_transaction 共享核心 `execute_borrowed`（扁平 `execute_repair_authorized` 委托）、precommit `bound_record_core_canonical`、
> witness canonical parser 门、p26_matrix（24 fault/16 threat）；transaction 请求 freshness 由 Option 改必填并携带 AuthoritySnapshot；
> `af-spec` 新增 `runtime_execution_security_closure/` 与第十八 spec-check 子命令；
> `tools/execution-security-closure-oracle.py`（stdlib，100 case，A–J）；release probe 扩至 36 编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-execution-security-closure/`（8 投影 + 语料 + README），previous_draft 溯源 P25。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P26 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P26-01 / v6 §25.6（§3） | freshness 是 Option，None 可提交 | 字段改必填引用 + 提交点无条件 guard，无 None 成功路径 | authority_freshness 16、da_transaction 12、execution_closure 6 | MODEL_VERIFIED | 跨进程权威合同 |
| INV-P26-02 / v6 §24.20（§4-5） | 扁平 repair 独立 record_use→append | execute_borrowed 单一写核心，扁平入口委托，clone-and-swap 消除半事务 | repair_path_closure 4、repair_transaction 6、repair_retention 8 | MODEL_VERIFIED | R-B 独立所有者非原子 |
| INV-P26-03（§7） | String 生成器可产出 parser 拒绝的 key | bound_record_core_canonical + witness parse 门，非法 key 无法授权 witness | commitment_enforcement 3、commitment_producer 7 | MODEL_VERIFIED | 正式编码规范 |
| INV-P26-04 / v6 §24.16（§6） | guard 不读真实 grant/policy 对象 | 必填 GrantAuthorityBinding + snapshot 实时校验状态/revision/scope，缺源 ECV-010 | authority_freshness grant 套件 5 | MODEL_VERIFIED | 生产 Policy Authority Store |
| INV-P26-05（§7） | 恢复事实可能被合并 | 四平面保持，ACK 只查询，易失丢失诚实标记 | da_transaction、repair_transaction recovery | MODEL_VERIFIED | durable ACK 合同 |
| INV-P26-06（§13） | 历史回归风险 | FTV/AEV/SAV 保留，AF 枚举 FTV/ECV 双映射，历史 corpus 字节不变 | 18 门禁全 EXIT=0 | MODEL_VERIFIED | Normative Source |
| INV-P26-07（§15） | 门禁/oracle/probe 证据链 | 第 18 门禁 100/100、36 probe 负例、tamper 负例 4 类 | execution_security_closure 9 | MODEL_VERIFIED | guardian/cgroup 未运行 |
| INV-P26-08（§15） | 模型证据被过度声称 | ECV-023/ECV-024 与 PARTIAL 裁定阻断生产声称 | durable_prototype、approval 投影 | MODEL_VERIFIED | durable backend 阻断 |

### 30.1 P26 稳定错误码（ECV-001..024）

ECV-001 缺失新鲜性；002 旧权威修订；003 stale fence；004 CAS 冲突；005 ledger owner；006 冲突重投递；
007 grant 来源缺失；008 grant 撤销；009 policy 收窄/过期；010 缺权威机器来源；011 旧 repair 入口；
012 repair 半事务；013 proof 重复消费；014 repair ACK 未知；015 repair 恢复不可信；016 非规范 commitment 生产；
017 legacy 授权；018 unknown 版本；019 无 canonical key 的 witness；020 非法状态推断；021 UNKNOWN 自动重试；
022 恢复证据不足；023 durable 过度声称；024 发布门错误开放。历史 AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV 全部保留不重编号。

### 30.2 P26 明确未达成与历史保持

- 无 DURABLE_BACKEND_APPROVED/PRODUCTION_DURABILITY_VERIFIED 等禁止声称；durable 原型仍 PARTIAL；
- AFIDL/ABI（775）、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 零修改；P17 patch 仍 applied=false；
- P18–P25 投影/门禁/矩阵/oracle 语料零改写（P23 `a83a56ce…`、P24 `ca8537c4…`、P25 `9a3382e8…` 保持）；
- 治理四计数保持 0、RELEASE_BLOCKED；测试 1685 → 1712（+27），结果行 200 → 204；无外部新依赖、无 fsync/网络/Provider/Signing。

## 31. Trusted Boundary / Repair Identity / Canonical Pre-commit（P27 追踪，2026-11-09）

> `af-audit-runtime` 新增 `authority_source.rs`、`precommit_gate.rs`、`fact_separation.rs`、`tbv.rs`、`p27_matrix.rs`；
> `af-spec` 新增 `runtime_trusted_boundary_transaction/` 与第十九 spec-check 子命令；
> `tools/trusted-boundary-transaction-oracle.py`（stdlib，112 case，A–J）；release probe 扩至 48 编译负例（编号 1–48 连续）。
> 制品位于未注册 `docs/implementation/drafts/runtime-trusted-boundary-transaction/`（8 投影 + 语料 + README），previous_draft 溯源 P26。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P27 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P27-01 / §4（§3-4） | 调用方可自造 snapshot+binding 自匹配 | `TestAuthoritySourceRegistry` 四级来源 + 密封 `VerifiedAuthoritySnapshotHandle` + 不可构造 `ProductionAuthorityRoot`；guard 先过 `verify_source` 再跑 ECV | trusted_authority 11、da_transaction 12 | MODEL_VERIFIED | 生产权威根不存在；跨进程 TOCTOU 未线性化 |
| INV-P27-02 / §6-7（§6-8） | 扁平 repair 与 coordinator 索引/身份分叉 | 聚合 `RepairTransactionLedger`（stream+proof registry+committed+proof_index）单一 swap；两入口共用 `RepairTransactionIdentity` 与冲突指纹；`RepairTransactionIdentity::create` 拒绝空身份 | repair_identity 9、repair_transaction 6、repair_path_closure 4、repair_retention/issuer 回归 | MODEL_VERIFIED | R-B 独立所有者仍需对账；durable 幂等索引缺失 |
| INV-P27-03 / §9（§9-10） | 非规范记录可先产生 ModelCommitFact | 密封 `VerifiedPreCommitRecord` + `commit_authorization_record`；受保护类别必须经 `ProtectedAppendPermit`；witness 门保留为第二层 | canonical_precommit 8、commitment_enforcement 3、action_gate/commit_witness 回归 | MODEL_VERIFIED | 内部类别词汇非 wire 冻结；V3 未实现 |
| INV-P27-04 / §10（§10） | 事实可跨平面推断 | 七事实 `SecurityFactTable`，每平面独立证据引用；TBV-024/025/026 阻断推断 | security_fact_separation 6 | MODEL_VERIFIED | Provider UNKNOWN 外部不可恢复 |
| INV-P27-05 / §12（§12） | durable 准入缺六态标签与环境输入 | 六态 `PrototypeEvidenceLabel` + 环境证据（含 emergency_ro 历史）+ 20/15/12 复核；裁定保持 PARTIAL | durable_prototype_admission 6 | MODEL_VERIFIED | 无 fsync/rename 证据；专用分区/管理员批准缺失 |
| INV-P27-06（§13） | 历史回归风险 | TBV 纯新增；AUV…ECV 全部保留；P18–P26 corpus/投影零改写；AF/ECV 双映射未动 | 19 门禁全 EXIT=0、1765 测试全绿 | MODEL_VERIFIED | Normative Source 仍为内部草案 |
| INV-P27-07（§15） | 门禁/oracle/probe 证据链 | 第 19 门禁 112/112、48 probe 负例、tamper 负例 4 类 | trusted_boundary_transaction 9 | MODEL_VERIFIED | guardian/cgroup 未运行 |
| INV-P27-08（§15） | 模型证据过度声称 | TBV-027/028 + PARTIAL 裁定 + 九项允许/七项禁止成熟度声明 | approval 投影、durable 复核 | MODEL_VERIFIED | durable backend 阻断未解除 |

### 31.1 P27 稳定错误码（TBV-001..028）

TBV-001 自供 snapshot 不可信；002 自洽非权威；003 snapshot 未注册；004 修订自增；005 旧 handle；006 外来权威来源；
007 生产权威根不可达；008 当前修订已推进；009 来源身份变更；010 store/来源绑定不符；011 无信任来源的 proof；012 缺机器合同；
013 无事务身份的 repair；014 repair 身份冲突；015 proof 跨事务复用；016 committed 索引被绕过；017 无提交的直接 proof 使用；
018 无 permit 的受保护追加；019 非规范 pre-commit；020 legacy pre-commit 授权；021 未知 pre-commit 版本；022 记录/key 不符；
023 提交后重绑定；024 audit 冒充 admission；025 UNKNOWN 降级 NOT_APPLIED；026 恢复事实不足；027 durable 原型过度声称；028 发布门错误开放。
历史 AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV 全部保留不重编号；`AuditError` 新增 TBV-018 映射（受保护追加 permit）。

### 31.2 P27 明确未达成与历史保持

- 无 DURABLE_BACKEND_APPROVED/PRODUCTION_AUTHORITY_ROOT_VERIFIED/PRODUCTION_DURABILITY_VERIFIED 等禁止声称；durable 原型仍 PARTIAL；
- AFIDL/ABI（775）、14 digest domain、22/11/13/5 词汇、Journal/Reducer/P3 零修改；P17 patch 仍 applied=false；
- P18–P26 投影/门禁/矩阵/oracle 语料零改写（P23 `a83a56ce…`、P24 `ca8537c4…`、P25 `9a3382e8…`、P26 `89d8ed86…` 保持）；
- 治理四计数保持 0、RELEASE_BLOCKED；测试 1712 → 1765（+53：runtime +44、af-spec +9），结果行 204 → 211；无外部新依赖、无 fsync/网络/Provider/Signing。

## 32. Protected Permit Provenance / Full Binding Commit Closure（P28 追踪，2026-11-09）

> `af-audit-runtime` 新增 `pav.rs`、`commit_binding.rs`、`p28_matrix.rs`，重写 `stream.rs` 许可模型与 `witness.rs` 提交入口；
> `af-spec` 新增 `runtime_protected_append_binding_closure/` 与第二十 spec-check 子命令；
> `tools/protected-append-binding-closure-oracle.py`（stdlib，120 case，A–J）；release probe 48 → 60 连续编译负例。
> 制品位于未注册 `docs/implementation/drafts/runtime-protected-append-binding-closure/`（8 投影 + 语料 + README），previous_draft 溯源 P27。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P28 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P28-01 / §3 | `ProtectedAppendPermit::explicit` 任意字符串自授权 | 删除字符串工厂；permit 改为操作/stream/revision 密封绑定；唯一公开 TEST_ONLY 工厂强制 P27 registry handle；三类 issuer 保持 pub(crate) | protected_permit 7、release probe #49-60 | MODEL_VERIFIED | 进程内代码执行在模型外 |
| INV-P28-02 / §4 | 受保护 commit 仅做 parser 编码校验 | 区分 Encoding vs Authorization Binding；新增 `VerifiedCommitTarget` 重算 commitment、校验活记录指纹/stream/seq；`commit_in_model` 拒绝受保护类别（PAV-023） | full_binding_commit 6、canonical_precommit 回归 | MODEL_VERIFIED | 绑定材料为模型制品 |
| INV-P28-03 / §5 | permit/record/fact 可跨对象复用 | 密封 `ProtectedOperationBinding`；跨类别/stream/proof/run-epoch/replay 全部失败关闭；PC-01..12 反例 | protected_identity_matrix 8 | MODEL_VERIFIED | 索引为易失内存 |
| INV-P28-04 / §6 | 替代入口可能绕过同一权威边界 | 通用 append、受保护 append、通用/专用 commit、witness、repair/correction/pre-action 全部服从同一 permit+full-binding 边界；通用投影路径不回归 | 20 门禁、1799 全量测试 | MODEL_VERIFIED | 类别词汇为内部草案 |
| INV-P28-05 / §8 | 模型证据可能被当作持久化 | 六态复核保持 PARTIAL；emergency_ro 历史保留；PAV-026/027/028 阻断过度声称；无真实后端实现 | durable_prototype_admission 6、p28_matrix 4 | MODEL_VERIFIED | durable backend/跨进程/ACK 合同缺失 |
| INV 词汇/治理 / §9,§17 | 历史回归风险 | PAV-001..030 纯新增；AUV…TBV 全部保留；P18–P27 corpus/投影零改写；22/11/13/5、ABI 775、14 domain、P17 applied=false 不变 | 20 门禁全 EXIT=0、probe 60 负例 | MODEL_VERIFIED | Normative Source 仍内部 |

### 32.1 P28 稳定错误码（PAV-001..030）

PAV-001 任意引用许可；002 TEST_ONLY 提升；003 字面量伪造；004 未识别 issuer；005 来源缺失；006 来源混淆；007 缺操作绑定；
008 类别错配；009 外来操作；010 外来 stream；011 外来 proof；012 外来 run/epoch；013 旧修订重放；
014 有编码无绑定；015 commitment 绑定不符；016 记录核心不符；017 验证对象跨记录；018 提交目标不符；019 legacy 授权；020 append 身份不符；
021 commit 冒充 witness；022 witness 冒充 admission；023 通用入口受保护提交；024 staged 未完整验证；025 无提交身份的重放；
026 durable 合同冒充后端；027 请求生产权威根；028 跨进程权威；029 冻结治理篡改；030 发布门错误开放。
历史 AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV 全部保留不重编号。

### 32.2 P28 明确未达成与历史保持

- 禁止的九项生产成熟度声明全部不可达；durable 原型仍 PROTOTYPE_CONTRACT_PARTIAL；
- 无 DURABLE_BACKEND_APPROVED/PRODUCTION_*；测试 1765 → 1799（+34：runtime +25 跨 4 个新二进制，af-spec +9），结果行 211 → 216；
- P18–P27 投影/门禁/矩阵/oracle 语料零改写；治理四计数 0、RELEASE_BLOCKED；无外部新依赖、无 fsync/网络/Provider/Signing。

---

## §33 P29 能力域隔离与操作绑定消费（Test Capability Domain Isolation / Operation-bound Permit Consumption）

> `af-audit-runtime` 新增 `pcv.rs`（PCV-001..032）、`capability.rs`（密封能力域/边界令牌/三平面事实表）、`consumption.rs`（类型化请求、活上下文、单一消费账本、六态恢复）、`p29_matrix.rs`（28 faults/20 threats）；
> `stream.rs` 许可绑定新增 `record_binding`，机械层 `append_protected` 收为 pub(crate)；`commit_binding.rs` 目标新增 revision/transaction/head 钉绑与 `revalidate`；`witness.rs` 提交入口改为域入参+幂等索引；`durable_prototype.rs` 新增 14 项 LOCAL_DURABLE_PROTOTYPE_ADMISSION_REVIEW。
> `af-spec` 新增 `runtime_capability_domain_consumption/` 与第二十一 spec-check 子命令；`tools/capability-domain-consumption-oracle.py`（stdlib，128 case，A–J；OCV 前缀已被 af-spec oracle 占用，P29 登记 PCV）；release probe 60 → 72 连续编译负例，新增外部运行时 harness。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P29 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P29-01 / §3 | TEST_ONLY 可端到端运行但域未显式化，生产提升路径只靠约定 | 密封 `VerifiedPermitDomain` 与 `TestModelAuthorityBoundary`（pub(crate) mint）；`ProtectedCapabilityDomain` 仅由受控验证函数派生；PCV-001..006 阻断自声明/提升/生产域 | capability_domain 8、release_runtime_surface 3、probe #61-63/#67 | MODEL_VERIFIED | 无生产权威根；边界令牌为编译期隔离 |
| INV-P29-02 / §4 | 绑定只在签发时密封，消费点不强制 | `ProtectedAppendRequest`+`ProtectedOperationContext`+`PermitConsumptionLedger` 在消费点重比 operation/proof/material/revision/stream/head/run-epoch；`append_protected` 收为 pub(crate) | operation_consumption 12、rebind_matrix OB-01..16、probe #65/#66 | MODEL_VERIFIED | 账本为进程内易失状态 |
| INV-P29-03 / §4 | 签发与消费的权威修订可能不一致 | TEST_ONLY 上下文构造即 `resolve_current`（PCV-007/008）；AuthorityIssued 上下文仅 pub(crate) 可建；修订不等即 PCV-017 | capability_domain 外域/陈旧测试、rebind OB-04/14/16 | MODEL_VERIFIED | 撤销传播仅模型内 |
| INV-P29-04 / §7 | 同一 target 可产生多个冲突 fact；无事务/revision 钉绑 | target 8 字段（+revision/transaction/observed_head）；提交时 `revalidate`（PCV-021..023）；`protected_index` 幂等返回同 generation，冲突 PCV-024；fact 域旁表 | commit_freshness 6、full_binding_commit 回归 | MODEL_VERIFIED | 事务 id 为模型字符串 |
| INV-P29-05 / §8 | permit/record/commit 解释可漂移 | 单一消费 permit 指纹索引（PCV-019）、append 身份幂等/冲突（PCV-024）、六态 `PermitRecoveryVerdict`（PCV-026..029）；ACK 丢失只查询 | operation_consumption 恢复测试、p29_matrix 4 | MODEL_VERIFIED | 无持久 ACK/单用途语义 |
| INV-P29-06 / §10 | preflight 可能被误读为后端授权 | 14 项 `LocalDurablePrototypeAdmissionReview`，恒 PARTIAL；`reject_preflight_authorization`（PCV-030）与 TBV-027 双守卫 | gate-21 模型验证、oracle I 组 12 case | MODEL_VERIFIED | emergency_ro 历史与机器合同仍缺失 |
| INV 词汇/治理 / §11,§20 | 前缀冲突与历史回归风险 | PCV-001..032 纯新增；OCV 保持 af-spec oracle 校验族；AUV…TBV/PAV 全部保留；P18–P28 corpus/投影零改写；22/11/13/5、ABI 775、14 HashV1 domain、P17 applied=false 不变 | 21 门禁全 EXIT=0、probe 72、1860 全量测试 | MODEL_VERIFIED | RELEASE_BLOCKED；wire 未冻结 |

### 33.1 P29 稳定错误码（PCV-001..032）

PCV-001 TEST_ONLY 能力提升；002 越过测试模型所有者；003 缺活 registry 解析；004 自声明域；005 测试事实冒充权威事实；006 生产域不可构造；
007 外来 registry handle；008 陈旧 handle；009 来源不可识别；010 权威引用不符；011 issuer/状态所有者不符；012 handle 未绑定消费 registry；
013 操作身份不符；014 操作/类别不一致；015 proof 身份不符；016 记录材料指纹不符；017 权威修订过期；018 run/epoch 不符；019 append 身份不符/单一消费冲突；020 外来 stream/head；
021 target 跨事务；022 target 修订移动；023 target 材料改变；024 重复事实冲突；025 target head 前进且非幂等查询；
026 无账本证据重放；027 恢复证据不足；028 易失状态丢失；029 ACK 丢失只查询；030 preflight 非后端授权；031 冻结治理篡改；032 发布门错误开放。
OCV 前缀保留给 `af-spec` runtime_oracle 校验族，未重编号。

### 33.2 P29 明确未达成与历史保持

- 九项禁止生产声明继续不可达；preflight 仍 PROTOTYPE_CONTRACT_PARTIAL，无 DURABLE_BACKEND_APPROVED；
- 测试 1799 → 1860（+61：runtime 新增 49 跨 6 个二进制+2 库内单测，af-spec +10），结果行 216 → 223；runtime doctest 保持 8；
- P18–P28 投影/门禁/矩阵/oracle 语料零改写；治理四计数 0、RELEASE_BLOCKED；无外部新依赖、无 fsync/网络/Provider/Signing/新 HashV1 domain。

## §34 P30 事务完整性与恢复谱系（Transaction Integrity / Recovery Lineage）

> `af-audit-runtime` 新增 `tiv.rs`（TIV-001..036）、`protected_transaction.rs`（十阶段故障枚举、候选-交换协调器、追加恢复分类）、`commit_binding.rs`（revalidate 改收密封修订）、`authority_source.rs`（`CurrentAuthorityRevision` 密封凭证）、`witness.rs`（`CommitAuthorityWorkingSet` 统一工作集、事务索引、聚合扫描、保护 witness 守卫）、`recovery_lineage.rs`（八态/四级证据/纯分类器）、`storage_contract.rs`（trait 合同 + 纯内存参考）、`durable_prototype.rs`（LOCAL_DURABLE_TEST_ENVIRONMENT_CANDIDATE）、`p30_matrix.rs`（32 faults/20 threats）。
> `af-spec` 新增 `runtime_transaction_integrity_recovery/` 与第二十二 spec-check 子命令；`tools/transaction-integrity-recovery-oracle.py`（stdlib，136 case，A–J；TIV 前缀经全仓审计无冲突）；release probe 72 → 84 连续编译负例，新增 `release_p30_surface` 运行时 harness（3）。
> 行格式：`source → previous gap → implementation → actual test → evidence level → remaining blocker`。

| source | previous gap | P30 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P30-01 / §3 | ledger 与 stream 顺序写入，存在半事务窗口 | `ProtectedAppendTransactionCoordinator` 候选克隆+单次 swap；`consume_and_append` 委托统一驱动，PCV 表面保留 | protected_transaction 12+6、release_p30_surface 3 | MODEL_VERIFIED | 仅单进程模型原子性，无崩溃/文件系统保证 |
| INV-P30-02 / §4 | fact/domain/index 分散写入且无聚合一发性 | 私有 `CommitAuthorityWorkingSet` 六字段；候选验证后一次 swap；`verify_aggregate_integrity` 双向扫描；`issue_protected_test_witness` 强制 domain | commit_aggregate 7、witness 单元 5 | MODEL_VERIFIED | 损坏模拟仅 cfg(test) 可达 |
| INV-P30-03 / §5 | 裸 u64 可被当作当前修订 | 密封 `CurrentAuthorityRevision` 仅 `resolve_current_revision` 活解析可铸造；TBV→TIV 边界映射；revalidate 改收凭证 | authority_revision 9 | MODEL_VERIFIED | 撤销传播仍为模型内 |
| INV-P30-04 / §6 | 恢复词汇分散，缺失平面可能被推断为成功 | 八态 `TransactionRecoveryState` + 四级 `LineageEvidenceLevel` + 纯 `LineageInputs` 分类器；ACK 丢失仅查询 | recovery_lineage 6 | MODEL_VERIFIED | 无跨进程恢复证据 |
| INV-P30-05 / §8 | 未来后端无合同，易产生第二状态机 | `TransactionStateStore` trait 十二能力 + `InMemoryTransactionStateStore`（CAS/fence/幂等），仅持有提交记录 | storage_contract 7 | MODEL_VERIFIED | 三类真实后端仅合同未实现 |
| INV-P30-06 / §9 | preflight 可能被误读为后端授权 | 14 项评审恒 PARTIAL；环境候选含只读事实且目录不创建；TIV-034/PCV-030 双守卫 | gate-22 I 组、probe #84 | MODEL_VERIFIED | 机器/目录/资源三项批准缺失 |
| INV 词汇/治理 / §10,§22 | 新族冲突与冻结回归 | TIV-001..036 纯新增；PCV/TBV 等全保留；22/11/13/5、ABI 775 不变；Cargo.lock MD5 不变；1860 → 1928 测试 | 22 门禁全 EXIT=0、probe 84、1928 全量测试 | MODEL_VERIFIED | RELEASE_BLOCKED；wire 未冻结 |

### 34.1 P30 稳定错误码（TIV-001..036）

001 消费无追加；002 追加无消费索引；003 候选校验失败；004 发布被拒；005 head CAS 冲突；006 permit 跨记录复用；007 permit 跨事务复用；008 追加工作集损坏；
009 fact 无 domain；010 fact 无索引；011 generation 不一致；012 索引悬空；013 保护 witness 缺 domain；014 聚合发布被拒；015 提交工作集损坏；
016 调用方自报当前修订；017 当前修订已推进；018 外来权威；019 权威源被替换；020 store owner 接管；021 缺密封当前修订；
022 ACK 丢失误判 NOT_APPLIED；023 恢复谱系断裂；024 恢复快照陈旧；025 快照不一致；026 易失损失冒充持久；027 UNKNOWN 盲重试；028 证据不足；
029 不支持的耐久性；030 存储 CAS 冲突；031 owner fence 被拒；032 内存提交冒充持久；033 重复状态机；034 durable 后端过声称；035 冻结面被改；036 发布门错误开放。
PCV-001..032 与全部历史诊断族零重编号。

### 34.2 P30 明确未达成与历史保持

- 十项允许模型级声明见 `approval-readiness.draft.json`；生产级声明（PRODUCTION_DURABLE_ATOMICITY_VERIFIED、DURABLE_BACKEND_APPROVED 等）继续不可达；
- 测试 1860 → 1928（+68：runtime 476 → 534 净增 58，af-spec 493 → 503 净增 10）；结果行 223 → 228（新增 5 个测试二进制）；spec-check 21 → 22；oracle 128 → 136；probe 72 → 84；
- P18–P29 投影/门禁/矩阵/oracle 语料零改写；五份历史 corpus MD5 不变；治理四计数 0、RELEASE_BLOCKED；无外部新依赖、无 fsync/网络/Provider/Signing/新 HashV1 domain。

## §35 P31 Release 可达事务权威闭包（Release Transaction Authority Closure）

> `af-audit-runtime` 新增 `liv.rs`（LIV-001..036）、`p31_matrix.rs`（32 faults/20 threats）、`tests/release_p31_surface.rs`（9 外部视角测试）；改造 `protected_transaction.rs`（新增单一聚合 `ProtectedAppendState`，一次克隆+一次 swap；协调器委托；旧双 `&mut` 入口降级为受限成功兼容薄层）、`witness.rs`（三信号失败关闭的统一 witness 守卫 `is_protected_fact`、提交前最终新鲜度围栏、cf11/cf12 反例）、`binding.rs`（追加 PBV-022，不重编号）。
> `af-spec` 新增 `runtime_release_transaction_authority/{mod,oracle,projection}.rs` 与第二十三 spec-check 子命令 `release-transaction-authority-closure`；`tools/release-transaction-authority-oracle.py`（stdlib，144 case，A–J，12 类篡改负例，全部 BLOCKED）；release probe 84 → 96 连续编译负例，运行时 harness 复用 `release_p31_surface` 与 `release_p30_surface`。
> 行格式：`source → previous gap → implementation → actual test → evidence level → remaining blocker`。

| source | previous gap | P31 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P31-01 / §4 | 协调器仍把两个按值字段拆成两个 `&mut`，驱动两次赋值，无真正单一发布 | 新增 `ProtectedAppendState{stream,ledger}`，`run_protected_append` 一次克隆一次 `*state=...` swap；协调器仅委托；旧 `publish_protected_append` 改为克隆进临时聚合→单 swap→无故障回拆 | release_p31_surface 9（sp01/02/10/11/coordinator）、protected_transaction 全量 | MODEL_VERIFIED（聚合路径） | 旧双 `&mut` 成功入口仍回写两个外部所有者，panic/unwind 维度 UNVERIFIED → RESTRICTED_SUCCESS_PARTIAL |
| INV-P31-02 / §5 | 旧 `issue_test_witness` 不查 capability domain，可给受保护事实放行 | `is_protected_fact` 以 protected_index/fact_domains/transaction_index 三信号失败关闭；任一信号命中且 domain 缺失即 PBV-022；保护发行者仍 TIV-013；仅靠 protected_index 的失效打开被 cf12 证明关闭 | witness cf11、cf12、commit_witness b27 | MODEL_VERIFIED | 三信号全被剥离的极端损坏由 `verify_aggregate_integrity` 前置拦截，witness 入口不单独兜底 |
| INV-P31-03 / §6 | 仅在候选构建前解析一次，发布前无二次围栏 | `commit_authorization_record` 在 swap 前再次 `resolve_current_revision` 并以 `CurrentAuthorityRevision: PartialEq` 比较整份密封裁决（含 source 身份），不一致 TIV-017 | authority_revision ar06/ar07/ar08、第 23 门禁 E 组 | MODEL_VERIFIED | 单进程单所有者串行化结论；跨进程/分布式线性化 BLOCKED |
| INV-P31-04 / §7 | 各平面事实可能被错误推断（追加⇒消费⇒witness⇒准入） | 恢复八态与禁止推断链保持；聚合 `recover` 对缺失平面给 UNKNOWN/RECOVERY_REQUIRED，绝不重建 | release_p31_surface unknown/ack、recovery_lineage 投影 | MODEL_VERIFIED | 易失平面丢失无持久恢复 |
| INV-P31-05 / §9 | 存储可能演化为第二工作流状态机 | 维持 `TransactionStateStore` 纯内存两类实现，四类持久声称全拒；`evaluate_prototype_admission` 恒 PARTIAL | 第 23 门禁 H/I 组、durable 测试 | MODEL_VERIFIED | 无真实后端；PROTOTYPE_CONTRACT_PARTIAL 不升级 |
| INV-P31-06 / §22 | 新族冲突、冻结核回归、成熟度越界 | LIV-001..036 纯新增、PBV-022 追加；TIV/PCV/PBV/TBV 等全保留；22/11/13/5、14 域、ABI775、Spec74、Rules531 不变；治理四计数 0 | 23 门禁全 EXIT=0、probe 96、144 oracle | MODEL_VERIFIED | RELEASE_BLOCKED；wire 未冻结 |

### 35.1 P31 稳定错误码（LIV-001..036）与追加 PBV-022

LIV-001..008 单一发布/所有权；009..015 witness 入口/capability domain；016..022 提交时权威新鲜度；023..028 恢复/幂等/事实一致；029..033 存储合同/持久准入；034..036 治理/发布。追加 `PBV-022 ProtectedWitnessGuardRejected`（PBV 原止于 021，纯新增）。TIV-001..036、PCV-001..032 与全部历史诊断族零重编号；运行时实际报错沿用真实 Rust 路径发出的码（聚合驱动 TIV、witness PBV-022/TIV-013、新鲜度 TIV-017、过声称 FTV-020/TIV-029..036），LIV 为 af-spec 校验器对同一线性化条件的词汇。

### 35.2 P31 明确未达成、机器披露与历史保持

- 第 23 门禁不把兼容入口自动判为完整闭包：`single-publication.draft.json` 机器固定 `single_publication_fully_closed_across_all_entries=false`、旧路径 `RESTRICTED_SUCCESS_PARTIAL`、`panic_unwind_atomicity=UNVERIFIED`，并有 af-spec 测试 `single_publication_discloses_the_legacy_partial_boundary` 防止越标；
- 144 oracle 中 16 个 RUNTIME 实测、128 个 STRUCTURAL 真实类型/常量断言，逐案标注验证类型，STRUCTURAL 不冒充故障注入；五类 provenance/count/marker 篡改在 Rust 集成测试中真实被拒（LIV-036/失败裁定）；
- spec-check 22 → 23；oracle 136 → 144；probe 84 → 96；P18–P30 投影/门禁/矩阵/oracle 语料零改写（全量清点见 `p31-historical-evidence-inventory.md`，不再以五份子集代替）；治理四计数 0、RELEASE_BLOCKED；无外部新依赖、无 fsync/网络/Provider/Signing/新 HashV1 domain、无真实持久后端；
- 阶段裁定 `P31_PARTIAL_BLOCKED`：聚合主路径达成模型级单一发布，但 Release 可达旧成功入口的全路径单一发布在 panic/unwind 维度未闭合，故不使用 P31_COMPLETE_MODEL_VERIFIED。

## §36 P32 Legacy 状态所有权迁移与失败关闭（Legacy State Ownership / Unwind Safety）

> `af-audit-runtime` 新增 `lsv.rs`（LSV-001..040）、`p32_matrix.rs`（40 faults/24 threats）、`tests/legacy_migration.rs`（LM-01..16）、`tests/unwind_boundary.rs`（catch_unwind 三测试）；改造 `consumption.rs`（旧双 `&mut` 受保护写拒绝 LSV-001）、`recorder.rs`（移除自有 ledger，改收 `ProtectedAppendState`）、`repair.rs`（correction 改收聚合）、`protected_transaction.rs`（删除两个回拆 shim）、`witness.rs`（`CommitFactProtectionClass` 三态、`classify_fact`、UNKNOWN 失败关闭、class-loss 钩子）、`pcv.rs`（跨族 LSV-001 变体）。
> `af-spec` 新增 `runtime_legacy_state_ownership/` 与第二十四 spec-check 子命令 `legacy-state-ownership-closure`；`tools/legacy-state-ownership-oracle.py`（stdlib，152 case，A–J，24 RUNTIME + 128 STRUCTURAL，10 类篡改负例，全 BLOCKED）；release probe 96 → 108；运行时 harness 复用 legacy_migration/unwind_boundary。
> 行格式：`source → previous gap → implementation → actual tests → evidence level → remaining blocker`。

| source | previous gap | P32 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P32-01/02 / §4 | 三个 Release 入口仍回写两个外部所有者 | 旧 `consume_and_append` 受保护写返回 LSV-001 且零变更；recorder/correction 改收聚合；shim 删除；全部受保护成功走 `ProtectedAppendState` 单交换 | legacy_migration 9、release_p31_surface sp06、release_runtime_surface | MODEL_VERIFIED | 仅模型所有权；无生产后端 |
| INV-P32-03 / §5 | 仅靠可同时损坏的辅助索引判受保护 | 权威 `CommitFactProtectionClass` 与事实同候选提交，由不可变 category 派生；UNKNOWN 失败关闭 | witness fc01/fc07/fc_unknown（10 单测） | MODEL_VERIFIED | class 损坏仅 cfg(test) 可达 |
| INV-P32-04 / §6 | panic/unwind 未建模，易与 abort/crash 混淆 | catch_unwind 证明交换前 unwind 零变更且所有者可复用；四类故障区分；Drop/内部可变性/unsafe 源码审计为零 | unwind_boundary 3 | PRE_PUBLICATION_UNWIND_MODEL_VERIFIED | process abort/真实 crash/文件系统恢复 BLOCKED |
| INV-P32-05 / §3 | symbol 名称被误当作不可变 Rust 合同 | 四级约束审计；JSON 字节冻结 ≠ API 冻结；无 NORMATIVE_PUBLIC_CONTRACT，FROZEN_CONTRACT_CONFLICT=0 | 24 门禁 + 兼容性清单 | MODEL_VERIFIED | 无 |
| INV-P32-06 / §8 | PARTIAL 可能被误读为后端授权 | 评审保持 PARTIAL；四类 durability claim 全拒；审批输入仅备独立授权 | gate24 H 组、durable 测试 | MODEL_VERIFIED | 真实后端需另行授权 |
| 词汇/治理 / §9,§19 | 新族冲突与冻结回归 | LSV-001..040 纯新增、历史诊断族零重编号；22/11/13/5、14 域、ABI775、Spec74、Rules531 不变；四计数 0 | 24 门禁全 EXIT=0、probe 108、152 oracle | MODEL_VERIFIED | RELEASE_BLOCKED；wire 未冻结 |

### 36.1 P32 稳定错误码（LSV-001..040）与跨族 LSV-001

LSV-001..012 legacy API/所有权；013..020 受保护事实三态分类；021..027 panic/unwind 模型；028..033 恢复/幂等；
034..037 历史兼容；038..040 durable 准入/治理。`PermitConsumptionError::LegacyDualOwnerProtectedWriteRejected`
实际发出 `LSV-001`（跨族，沿用 AuditError→TBV-018 先例），PBV-022 与 TIV/PCV 全保留零重编号。

### 36.2 P32 明确未达成、机器披露与历史保持

- `single-publication.draft.json` 将 `legacy_dual_owner_success_entries=0`、`single_publication_fully_closed_across_all_entries=true`、`protected_fact_unknown_fallback=REJECT` 机器固定，并有 af-spec 测试防越标；
- 152 oracle 中 24 个 RUNTIME 实测、128 个 STRUCTURAL 真实类型/常量断言，逐案标注，不改名凑数；provenance/count/marker/expected 篡改在 Rust 集成测试真实被拒（LSV-040）；
- spec-check 23 → 24；oracle 144 → 152；probe 96 → 108；P18–P31 投影/门禁/矩阵/oracle 字节零改写；治理四计数 0、RELEASE_BLOCKED；无外部新依赖、无 fsync/网络/Provider/Signing/新 HashV1 domain、无真实持久后端；
- 阶段裁定 `P32_MODEL_CLOSED`（所有权与失败关闭在模型内闭合），但生产级崩溃/分布式/持久原子性仍 BLOCKED，不构成生产成熟度。

## §37 P33 受限本地持久化原型（Restricted Local Durable Prototype / Crash Consistency）

> `af-audit-runtime` 新增 `dlv.rs`（DLV-001..048）、`durable/`（snapshot 编解码、store 提交/指针/恢复、九类 recovery verdict、22 故障点）、`p33_matrix.rs`（40 faults/24 threats）、`tests/local_durable_prototype.rs`（12 真实文件 I/O 测试）；crate-internal 重建器（`AuditStream::from_persisted`、`PermitConsumptionLedger::from_persisted` 等）。
> `af-spec` 新增 `runtime_local_durable_prototype/` 与第二十五 spec-check 子命令 `local-durable-prototype-closure`；`tools/local-durable-prototype-oracle.py`（stdlib，160 case，77 RUNTIME + 83 STRUCTURAL，12 类篡改负例，全 BLOCKED）；release probe 108 → 120。
> 行格式：`source → previous gap → implementation → actual test → evidence level → remaining blocker`。

| source | previous gap | P33 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P33-01 / §4 | 无真实持久化，状态仅在内存 | 文件 Store 从 P32 `ProtectedAppendState` 派生单 owner 快照，不拆多文件提交 | local_durable_prototype dl01/02 | LOCAL_FILE_IO_OBSERVED | 仅 stream/ledger/索引平面，commit-fact/witness 不自动恢复 |
| INV-P33-02 / §6 | write 成功不等于 durable | ACK 仅在 temp→sync→generation rename→dir sync→pointer 写入/sync/rename→根 sync 后返回 | dl01、gate25 C/D 组 | LOCAL_SYNC_SEQUENCE_OBSERVED | 非断电原子性 |
| INV-P33-03 / §7 | 恢复可能信任损坏字节 | 重验 magic/version/length/digest/store identity/fence，重算 stream 链 | dl04/05/06、recovery 单测 | LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED | 恶意管理员篡改无签名保护 |
| INV-P33-04 / §10 | 恢复可能重复/冲突事实 | 重建 ledger 单用途索引，同身份异材料拒绝，重投幂等 | dl07、gate25 F 组 | LOCAL_FILE_IO_OBSERVED | 外部 Provider 仍 UNKNOWN |
| INV-P33-05 / §11 | 文件操作可能逃逸沙箱 | `ensure_within` 拒穿越/符号链接/根外路径，owner marker，逐文件归属清理 | dl10、H 组、probe 109-120 | STRUCTURAL+RUNTIME | 标准库能力外的攻击面标 BLOCKED |
| INV-P33-06 / §12 | 本地可重读 ≠ 断电证明 | 能力矩阵把 power-loss/abort 固定 UNVERIFIED，仅正常重启证据 | dl12、durability 投影 | REAL_CRASH_RECOVERY_UNVERIFIED | 真实断电/abort 需独立授权 |
| INV-P33-07 / §10.3 | 实验后端可能变生产权威 | Store 仅产出 LOCAL_PROTOTYPE 回执，无生产 ACK/witness/admission 构造路径 | dl12、probe 115 | STRUCTURAL_VERIFIED | 生产后端 BLOCKED |
| 词汇/治理 / §13,§22 | 新族冲突与冻结回归 | DLV-001..048 纯新增、历史族零重编号；22/11/13/5、14 域、ABI775、Spec74/Rules531 不变；四计数 0 | 25 门禁全 EXIT=0、probe 120、160 oracle | MODEL+LOCAL I/O | RELEASE_BLOCKED；wire 未冻结 |

### 37.1 P33 稳定错误码（DLV-001..048）

DLV-001..006 沙箱准入；007..014 快照编码/完整性；015..024 文件提交/sync/rename；025..034 恢复/重放/损坏；
035..040 路径/预算/归属；041..045 持久性声明边界；046..048 治理/发布。全部由 `LocalDurableFaultPoint` 与 store/编解码
真实执行路径发射，未执行场景不登记为已验证。

### 37.2 P33 证据等级与未达成

- 证据按 STRUCTURAL_VERIFIED / IN_MEMORY_RUNTIME_VERIFIED / LOCAL_FILE_IO_OBSERVED / LOCAL_SYNC_SEQUENCE_OBSERVED /
  LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED / DETERMINISTIC_IO_FAULT_VERIFIED / REAL_CRASH_RECOVERY_UNVERIFIED /
  POWER_LOSS_DURABILITY_UNVERIFIED 分级，不合并为单一 PASS；160 oracle 中 77 个真实 RUNTIME（≥64 目标）。
- spec-check 24 → 25；oracle 152 → 160；probe 108 → 120；P18–P32 投影/门禁/矩阵/oracle 字节零改写（MD5 核对）；
  Cargo.lock 字节不变（std-only 编解码，无新依赖）；治理四计数 0、RELEASE_BLOCKED；无 fsync 之外的真实断电/强杀/umount 实验。
- 阶段裁定 `P33_RESTRICTED_LOCAL_PROTOTYPE_VERIFIED`（模型 + 受限本地 I/O 范围内闭合），生产级崩溃/断电/分布式/持久权威仍 BLOCKED。

## §38 P34 受控崩溃恢复与单写者栅栏（Controlled Crash Recovery / Single-writer Fencing）

> `af-audit-runtime` 新增 `lcr.rs`（LCR-001..048）、`durable/crash/`（admission、barrier 十五屏障、child 专用子二进制、classification 九分类、cleanup、identity、inventory 十阶段崩溃窗口、store、supervisor、writer 守卫/纪元）、`p34_matrix.rs`（48 faults/28 threats）、`tests/local_crash_recovery.rs`（27 真实受控终止 harness 测试）。
> `af-spec` 新增 `runtime_local_crash_recovery/`（mod/oracle/projection）与第二十六 spec-check 子命令 `local-crash-recovery-fencing`；`tools/local-crash-recovery-oracle.py`（stdlib，可 `python3 -I` 复跑，168 case = 96 RUNTIME + 72 STRUCTURAL，含 27 真实 child_termination，全 BLOCKED，MD5 `53415e40…`）；release probe 120 → 132（121..132）。
> 行格式：`source → previous gap → implementation → actual test → evidence level → remaining blocker`。

| source | previous gap | P34 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P34-01 / §3.2-3.4（A 组 16） | 崩溃实验无机器准入，强杀可能越权 | 九检查 `evaluate_crash_admission`，三态 Admitted/Partial/Blocked，预算 64MiB/128 文件/1000 事务/64 轮且不超 P33 上限，fail-closed 发 LCR-001..006 | gate26 A 组、admission 单测 | CONTROLLED_CHILD_TERMINATION_OBSERVED | 非 Linux 平台与生产场景无准入路径 |
| §5 屏障协议（B 组 16） | 终止点不可重现，结论不可复现 | 15 个 `CrashPhase` + 四令牌行协议（READY/PHASE_REACHED/RESULT/RELEASE），无 sleep/轮询，畸形行 LCR-011..014 | gate26 B 组、barrier 单测 | CONTROLLED_CHILD_TERMINATION_OBSERVED | 屏障只覆盖受控子进程，不覆盖宿主调度 |
| 监督与受控终止（C 组 24，全 RUNTIME） | 无真实 kill/restart 证据 | supervisor 仅对本 run 拥有的 child 调 `terminate_verified`，非拥有 LCR-008、已退出 LCR-009、令牌不符 LCR-010；实验开关只读，普通模式诚实 NOT_RUN | 27 child_termination、12 集成测试（双模式） | CONTROLLED_CHILD_TERMINATION_OBSERVED | SIGKILL 不映射断电/宿主 fs 崩溃/生产持久性 |
| §6 ACK 边界（D 组 20，INV-P34-02） | ACK 丢失时可能误判 not-applied 或自动重投 | CA-01..08 八场景固定三元组，缺失 ACK 经 LCR-015/017 走查询式恢复；sync 前发布 LCR-016/020 | gate26 D 组、classification 单测 | LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED | 易失 ACK 的跨进程 exactly-once 未建立 |
| 单写者与纪元（E 组 18） | 多写者/旧纪元可能覆盖新状态 | `LocalSingleWriterGuard` + 持久 `writer.lock`，epoch 单调，冲突 LCR-031..037，接管需监督器确认退出证据 | gate26 E 组、writer 单测（含真实接管） | LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED | 仅同机协作式保证，同 uid 敌对进程威胁保持开放 |
| 恢复/损坏（F 组 18） | 恢复可能信任损坏快照或重置纪元 | 复用 P33 九 verdict 并新增九分类，损坏走 LCR-023..030，恢复不重置纪元/不铸造 witness | gate26 F 组、recovery 测试 | LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED | 无签名，恶意管理员篡改不在威胁模型内闭合 |
| 孤儿/清理（G 组 16、H 组 16） | 孤儿文件可能被当提交事实，清理可能越界 | 十阶段崩溃窗口审计（inventory），`ensure_within` 收容、`crash_safe_cleanup` 按 owner 归属、未知证据保留（LCR-038..043） | gate26 G/H 组、cleanup 测试；沙箱零残留 | LOCAL_FILE_IO_OBSERVED + CONTROLLED_CHILD_TERMINATION_OBSERVED | 标准库权限外攻击面仍 BLOCKED |
| 历史兼容（I 组 12，全 STRUCTURAL） | 新阶段可能改写冻结面 | LCR 纯新增、AUV..DLV 零重编号；14 digest 域/22-11-13-5 opcode 面/ABI 775/Spec 74/Rules 531 不变；Cargo.lock 字节不变、无新外部依赖 | gate26 I 组、26 门禁全 EXIT=0 | STRUCTURAL_VERIFIED | wire 布局未冻结，投影仍 INTERNAL_DRAFT |
| INV-P34-06/07 证据纪律（J 组 12，全 STRUCTURAL） | 受控实验可能被提升为生产结论 | 四个过度声明编译期钉 false，治理四计数 0，LCR-044..048 钉 RELEASE_BLOCKED；投影四标记 + `ratified:false` | gate26 J 组、probe 121..132（E0603/E0616） | POWER_LOSS_DURABILITY_UNVERIFIED / PRODUCTION_CRASH_CONSISTENCY_UNVERIFIED | 生产持久后端、断电、分布式线性化全部 UNVERIFIED/BLOCKED |

### 38.1 P34 稳定错误码（LCR-001..048）

001..006 实验准入；007..014 子进程归属/相位屏障；015..022 提交指针/ACK 不确定性；023..030 恢复/快照一致性；
031..037 单写者/栅栏；038..043 孤儿/清理/沙箱；044..048 持久性声明/治理。48 码与 F48 故障行一一对应且全表唯一，
由真实监督器/守卫/恢复执行路径发射，未执行场景不登记为已验证；DLV/AUV.. 历史族零重编号。

### 38.2 P34 证据等级与未达成

- 证据按 CONTROLLED_CHILD_TERMINATION_OBSERVED / CONTROLLED_CHILD_RECOVERY_OBSERVED / LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED /
  LOCAL_SYNC_SEQUENCE_OBSERVED / LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED / LOCAL_FILE_IO_OBSERVED / STRUCTURAL_VERIFIED /
  POWER_LOSS_DURABILITY_UNVERIFIED / PRODUCTION_CRASH_CONSISTENCY_UNVERIFIED 分级，不合并为单一 PASS；168 oracle 中
  96 个 RUNTIME（含 27 个真实受控终止），72 个 STRUCTURAL，全部 `freeze_eligibility: BLOCKED`。
- spec-check 25 → 26（全 26 门禁 EXIT=0，oracle 序列 60→168）；probe 120 → 132；P18–P33 投影/门禁/矩阵/oracle
  字节零改写（MD5 核对，P33 160 例门禁无回归）；Cargo.lock 字节不变（`bb48df48…`，无新依赖）；治理四计数 0、
  RELEASE_BLOCKED；工作区 2046 测试 0 失败、fmt/clippy（-D warnings）双零。
- 阶段裁定 `P34_CONTROLLED_CRASH_RECOVERY_VERIFIED`（受控子进程终止 + 协作单写者 + 十阶段窗口范围内闭合）；
  真实断电、宿主文件系统崩溃、跨进程/分布式线性化、外部 exactly-once、生产持久后端仍 UNVERIFIED/BLOCKED。

## §39 P35 内核协作式写者排除与提交线性化（Kernel-assisted Local Writer Exclusion / Commit Linearization）

| source | previous gap | P35 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P35-01 / §4 内核锁准入（A 组 16） | P34 record lock 只是文件存在性记录，无内核态排他性 | `LocalKernelWriterGuard` 经 std `File::try_lock()`（flock LOCK_EX\|LOCK_NB）持有 open file description 级咨询锁；争用 KLV-001..008，CLOEXEC 默认不继承 | KL-01/02/03/14/16、PC-01..24（24 真实跨进程轮次）、gate R-08 | RUNTIME / RUNTIME_PROCESS（27 process cases） | 咨询锁不防同 UID 敌对进程（KLV-045 开放威胁） |
| INV-P35-02 / §4 锁身份（B 组 20） | 路径字符串可在 unlink+重建后指向不同对象 | `VerifiedLocalLockIdentity{device,inode}`，准入、提交入口、pointer 发布前三次校验；替换/别名/失效 KLV-009..016 | KL-06/07/08/09/10、SC-03/04/09、gap01..03、gate R-04/R-07/R-18 | RUNTIME | 内核不阻止 unlink，只保证检测不保证预防 |
| INV-P35-03 / §4 守卫生命周期（C 组 22） | 释放后的守卫可能被复用授权 | `release()` 置惰性并以 KLV-013/016 拒绝再提交；旧 `commit()` 无条件 DLV-006 且零副作用，唯一成功入口强制持锁并双重校验 | CL-01..08、KL-09/12/13、SC-01..10、gate R-01/R-02/R-03/R-09/R-11 | RUNTIME | 纯内存 commit 不在文件锁作用域（零 fs I/O，已登记） |
| INV-P35-03 / §4 写者纪元与指针修订（D20+E18） | 旧纪元/旧修订候选可能覆盖新状态 | validate_commit 对 epoch fence（KLV-017）、store 身份（KLV-018）、pointer/expected 修订（KLV-019/020）失败关闭；两个写者同时成功计数恒 0 | CL-03/04、KL-11/13、SC-05/06、SW-06/08、TK-11、gate R-05/R-06 | RUNTIME / RUNTIME_PROCESS | 无分布式/CAS 合同，仅本地单 store |
| INV-P35-04 / §3 受控接管（F 组 18） | 接管可能重置纪元/代际或无退出证据 | 复用 P34 supervisor/barrier/recovery，无第二状态机；flock 随子进程死亡由内核释放；孤儿不自我晋升（LCR-019），代际不回退 | TK-04/05/06（RUNTIME_TERMINATION）、KL-04、SW-05、KLV-025..032 | CONTROLLED_CHILD_TERMINATION_OBSERVED | SIGKILL 仅进程生命周期证据，非断电（LCR-044/KLV-047） |
| INV-P35-05 / §3 ACK 与恢复（G 组 18） | ACK 丢失可能被推断为 NOT_APPLIED 或触发盲目重投 | AckLoss 故障注入 → PUBLISHED_ACK_UNKNOWN 仅查询；五条禁止推断逐条有执法；恢复不产 witness/provider token；provider 合同缺失保持 ProductionEvidenceBlocked | TK-07/09/10/12、DL-02/04/05/09、gate R-15/R-16/R-17、KLV-031 | RUNTIME_FAULT_INJECTION / RUNTIME | 跨进程 exactly-once 仍 BLOCKED |
| INV-P35-06 / §2 探针独立性与语义（H 组 16） | 整 crate 失败会掩盖零诊断探针；编译通过被误当运行时安全 | verify-independent.py 逐探针独立 scratch 编译、own-span、白名单诊断、0 环境错误；semantic-coverage.py 九字段映射并机器禁止 COMPILE_PROBE_PASS⇒RUNTIME_SECURE；144/144 验证（132 历史 + 133..144 P35） | 144 独立探针、13 修复探针运行时守卫测试、CU-01..08 | RUNTIME + EVIDENCE | 8 个公共 API 语义永久依赖命名的运行时测试存在性 |
| §3.2 逐案证据（F/G 补充） | P34 27 项终止只有汇总 | TK-01..12 每条 18 字段 JSON（case/run/supervisor/child/barrier/锁/终止/纪元/修订/恢复身份/裁定/级别/token/store/root）；NOT_RUN 模式诚实写入门控记录 | p35_takeover_recovery（双模式）、evidence/p35-logs/takeover/ | RUNTIME_TERMINATION ×3、RUNTIME_PROCESS ×2、RUNTIME_IN_PROCESS ×6、FAULT ×1 | 历史 P34 27 项不回填逐案明细 |
| §4 沙箱清理（H 组） | 名称匹配批量删除可能误删未知归属 | CU-01..08：foreign owner、未知文件保留、持锁/活子进程拒绝、symlink 逃逸、UNKNOWN 恢复保留、run 间隔离；`/tmp` 只读清点（123 历史 + 17 操作员临时件，零删除） | p35_sandbox_cleanup、15-tmp-inventory.txt | RUNTIME | 历史 /tmp 残留待逐文件批准 |
| §3.3 真实 MSRV 合同（I 组 14） | clippy 抑制可冒充兼容性 | af-audit-runtime 声明 `rust-version="1.89"`（file_lock API），src 零 `incompatible_msrv`，13 处 let-chain 折叠为真实 lint 修复；工作区地板仍 1.85；精确 1.89 工具链未安装，仅 1.92/1.96 实测 | gate S-06/S-07/S-08、p35-compatibility-readiness.md | STRUCTURAL + 实测声明 | 精确 1.89 编译未执行，禁止虚标精确验证 |
| §5/§11 治理与冻结面（J 组 14） | 受控观察可能被提升为生产结论 | KLV-045..048/LCR-044..046 稳定码；advisory cap 字符串钉死；治理四计数 0、RELEASE_BLOCKED；14 digest/22-11-13-5 opcode/ABI775/Spec74/Rules531/Cargo.lock MD5 不变、无新依赖 | gate S-03/S-04、TK-12、27 门禁 EXIT=0 | STRUCTURAL_VERIFIED / POWER_LOSS_DURABILITY_UNVERIFIED | 生产持久后端/权威线性化/敌对防护全部 UNVERIFIED/BLOCKED |

### 39.1 P35 稳定错误码（KLV-001..048）

001..008 锁准入；009..016 身份/生命周期；017..024 纪元/提交栅栏；025..032 接管/恢复；033..038 探针证据完整性；
039..044 沙箱/清理；045..048 治理/过度声明。48 码连续唯一，与 F48 故障行一一对应；STRUCTURAL 与 RUNTIME 证据级别
在 `p35_matrix.rs` 诚实区分，未执行场景不登记为已验证；DLV/LCR/AUV.. 历史族零重编号。

### 39.2 P35 证据等级与未达成

- 独立 176-case Python oracle：RUNTIME 112（含真实跨进程竞争 27）、STRUCTURAL 61、EVIDENCE 3，14 类篡改自校验全部失败关闭；
  Gate 27 三阶段（模型合同 / 嵌入式 29 判定 + Python 报告 / 8 投影字节比对）EXIT=0；release probe 132 → 144 全独立验证。
- 新增测试净增长：af-audit-runtime 672 测试全绿（SC10、TK12、CU8、PC3 函数/24 真实进程轮、KL/CL/gap 既有），af-spec 547 测试全绿；工作区合计 2110 测试 0 失败；
  P18–P34 投影/门禁/语料字节零改写；Cargo.lock MD5 `bb48df48…` 不变、无新外部依赖；治理四计数 0、RELEASE_BLOCKED。
- 阶段裁定 `P35_LOCAL_KERNEL_WRITER_CLOSURE_VERIFIED`（内核协作式排他 + 提交线性化在受控本地沙箱闭合，
  见 §11.3 裁定条件）；同 UID 敌对进程防护、真实断电、宿主文件系统崩溃、生产权威线性化、外部 exactly-once
  仍 UNVERIFIED/BLOCKED，且 advisory 声明上限不随本裁定扩张。

## §40 P36 持久事务身份与重放闭合（Durable Transaction Identity / Replay Closure）

| source | previous gap | P36 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P36-01 / §3 物理与逻辑身份分离 | V0 快照头只记录最近一个事务身份，generation 被误读为业务事务 | 四层身份显式分离：物理 generation、逻辑 `transaction_identity`、受保护事实身份（record/permit/operation）、回执身份；`DurableTransactionIndex` 以事务身份为键 | ti01/ti02/ti10、gate S-01/R-01、184-case A 组 | RUNTIME | 本地原型，非生产持久后端 |
| INV-P36-02 / §4 同身份同材料幂等 | tk09 式重复提交生成新 generation，无去重合同 | 锁内读权威指针→索引 Replay 决策直接返回既有逻辑提交，无新 generation、无新事实、无指针移动（DTI-011/015） | ti02、ti08、ti09、dh11、px02/px07、gate R-02 | RUNTIME / RUNTIME_PROCESS | 仅本地重放安全，外部 exactly-once UNVERIFIED |
| INV-P36-03 / §4 同身份异材料冲突 | tk10 式异材料重绑定被无合同接受 | 材料摘要不符即 DTI-010；authority revision 漂移同判；跨事务 permit 复用 DTI-012（内存 TIV + 持久索引双重执法） | ti03、ti05/06、ti07、ar07、px03、tx_index 单测 | RUNTIME / RUNTIME_PROCESS | 摘要为内容完整性非来源认证 |
| INV-P36-04 / §5 权威磁盘头 CAS | 提交可只凭内存旧修订授权 | `commit_idempotent_with_kernel_guard` 锁内 `read_pointer` + V1 头加载，期望修订与磁盘不符 DTI-017/018/024，发布前二次锁内读 DTI-019；刷新后合法提交走 `refresh_disk_head` | dh01..dh08、dh14/15、px04/px05、gate R-04/R-05/R-06 | RUNTIME / RUNTIME_PROCESS | 咨询锁不防同 UID 敌对改写 |
| INV-P36-05 / §6 ACK UNKNOWN 持久证据 | 缺 ACK 易被推断为 NOT_APPLIED | `DurableTransactionQuery` 仅 Found/HistoryUnknown 两态；ACK 丢失阶段持久化在索引条目中，恢复只查持久事实（DTI-025..032） | ar01..ar12、ti08、ti16、px06、gate R-10/R-11 | RUNTIME | provider/网络 ACK 仍属外部系统 |
| INV-P36-06 / §7 损坏失败关闭 | 索引缺失可能被空历史替代 | V1 索引摘要 + 条目交叉验证（DTI-013/014/033/038）；截断/篡改/回滚/孤儿均给 Corrupted 或显式裁定，不伪造空索引（DTI-043） | ti12/13、ar08/09、integrity 6 案、tx_index 单测、gate R-08 | RUNTIME / STRUCTURAL | SHA-256 不防特权篡改者 |
| INV-P36-07 / §9 本地非外部 EOS | 本地幂等可能被营销为外部 EOS | DTI-044..048 治理码；gate 决定性字段钉死 external_exactly_once_verified=false、power_loss=false、RELEASE_BLOCKED | ar11、px07、gate S-08、184-case J 组 | STRUCTURAL_VERIFIED | 生产后端/权威/外部 EOS 全部 BLOCKED |
| §4.3/§9 V0/V1 兼容 | 隐式迁移会把不可证明历史当作完整索引 | V1 独立 magic `AFP36LS1`，V0 `AFP33LS0` 字节与编解码器零改写；V1 遇 V0 头返回 `LegacyV0WithoutIndex`，admit 拒绝（DTI-039/040），无隐式迁移路径 | ti15、integrity_v0、dh 兼容案、gate S-06/S-07/R-09 | RUNTIME | V0 历史事务确实不可证明 |
| §4.5 TI 反例矩阵 | 16 类身份/索引反例无系统覆盖 | TI-01..16 逐案落为可重跑测试，跨进程重开/受控终止由 p36-tx-child 独立进程承载 | p36_transaction_index、p36_process_stale_state | RUNTIME / RUNTIME_PROCESS | 真实断电仍 UNVERIFIED |
| §11 F52/T30 矩阵 | 威胁与故障无逐行证据级别 | `p36_matrix.rs` 输出 52 故障行（48 DTI + 4 跨族 KLV/DLV）与 30 威胁行，不可诚实执行的条件标 STRUCTURAL 与 blocker | p36_matrix 单测、gate S-04 | STRUCTURAL + 实测映射 | 22 项指定威胁中敌对同 UID 类保持 BLOCKED |
| §13 独立 184-case oracle | 自检语料可能反读 Rust 输出 | stdlib `python3 -I` 脚本独立派生 Expected；Actual 新鲜执行 cargo test、gate export、46 个 p36-tx-child 进程与 156 探针报告；15 篡改负例全 FAIL-CLOSED | tools/durable-transaction-identity-oracle.py | EVIDENCE / RUNTIME_PROCESS | 语料 freeze_eligibility=BLOCKED |
| §14 Release 探针 144→156 | 新私有面可能被外部构造 | 新增 #145..#156 覆盖 tx_index/tx_store/snapshot_v1 私有模块、条目私有字段、V1 编码与不存在的 EOS 方法；156/156 独立编译、0 环境错误 | verify-independent、semantic-coverage、verify.sh | EVIDENCE | 公共 API 运行时守卫仍依赖命名测试存在性 |
| §19 冻结面与治理 | 新阶段可能重编号历史诊断/扩张声明 | DLV/LCR/KLV/AUV.. 零重编号；14 digest/22-11-13-5 opcode/ABI/Spec/Rules 不变；Cargo.lock MD5 `bb48df48…` 不变、无新外部依赖；治理计数 0、RELEASE_BLOCKED | gate S-05、28 门禁 sweep | STRUCTURAL_VERIFIED | 生产授权仍需独立阶段 |

### 40.1 P36 稳定错误码（DTI-001..048）

001..008 事务身份/材料；009..016 持久幂等/冲突；017..024 磁盘头 CAS；025..032 ACK/恢复；
033..038 快照/索引完整性；039..043 V0/V1 兼容；044..048 治理/过度声明。48 码连续唯一，
与 F01..F48 故障行一一对应；F49..F52 为继承自 P35 的跨族 KLV-017/018/019 与 DLV-022
执法点。STRUCTURAL 与 RUNTIME 证据级别在 `p36_matrix.rs` 诚实区分。

### 40.2 P36 证据等级与未达成

- Gate 28 三阶段（模型合同 0 错误 / 嵌入式 29 判定：16 RUNTIME + 1 RUNTIME_PROCESS + 8 STRUCTURAL + 4 EVIDENCE /
  8 投影字节比对）EXIT=0；独立 184-case oracle：RUNTIME 132、RUNTIME_PROCESS 46、EVIDENCE 6，
  failed=0，15 篡改自校验 PASS；release probe 144 → 156 全独立验证。
- 阶段裁定 `P36_LOCAL_DURABLE_TRANSACTION_IDENTITY_VERIFIED` 的适用范围严格限制为：
  协作式 Linux 进程、advisory flock、受控本地沙箱内的持久事务身份、重放幂等、冲突拒绝与
  磁盘头 CAS。同 UID 敌对进程防护、真实断电、宿主文件系统崩溃、生产权威线性化、
  外部 exactly-once 仍 UNVERIFIED/BLOCKED。

## §41 P37 有界持久历史回收与重放保持（Durable History Retention / Safe Reclamation）

| source | previous gap | P37 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P37-01 / §5 物理回收不丢逻辑历史 | 旧 generation 文件无资格证明，名称匹配即可被删 | 十谓词资格证明：头快照必须已继承候选索引全部条目、回执身份与受保护事实（`head_inherits_historical_index`） | rt02、gc01/gc02、gc08、gate R-03/R-04 | LOCAL_FILE_RECLAMATION_OBSERVED | 本地原型，非生产持久后端 |
| INV-P37-02 / §5 tombstone 不可遗忘 | 压缩可能静默丢弃事务身份 | 索引为 V1 头快照内累计嵌入结构，无裁剪 API；HRV-017..023 保持不可达结构码 | rp01..rp04、ugc04、gate R-06/R-20 | LOCAL_REPLAY_AFTER_GC_VERIFIED / STRUCTURAL | 索引须适配 4MiB 快照预算 |
| INV-P37-03 / §6 维护共享内核写者边界 | 维护可能绕过 guard 直接删文件 | `LocalHistoryMaintenance` 全部变更操作以 `&LocalKernelWriterGuard` 为参数；无守卫入口恒返回 HRV-010 | gc_unmaintained、rt07、gate R-13、probe #160 | LOCAL_FILE_RECLAMATION_OBSERVED | advisory flock 不防同 UID 敌对者 |
| INV-P37-04 / §6 维护不改写业务提交 | 回收可能移动指针或制造事实 | 引擎只 unlink 合格历史 generation，从不写 pointer/generation；UGC-04 断言事实数与代际不变 | ugc04、gc08、gate R-20 | LOCAL_FILE_RECLAMATION_OBSERVED | — |
| INV-P37-05 / §8 配额失败关闭 | 容量压力可能触发历史删除 | `evaluate_commit_capacity` 纯预检映射 HRV-025..028；禁止路径 HRV-030；无可回收候选 HRV-032；拒绝先于任何指针/事实/permit 变更 | cp01..cp08、gate R-14/R-15、capacity 单测 | LOCAL_CAPACITY_FAILURE_VERIFIED / IN_MEMORY_RUNTIME | 64MiB/1000tx 由 128 文件预算先绑定，纯评估器补证 |
| INV-P37-06 / §9 回收后重放/ACK 不回退 | GC 后重放可能产生新事实或把 UNKNOWN 推断为 NOT_APPLIED | 头索引累计保持：RP-01 幂等、RP-02 DTI-010、RP-03 DTI-012、RP-04 回执 Found、RP-05 HistoryUnknown | rp01..rp08、gate R-05..R-08 | LOCAL_REPLAY_AFTER_GC_VERIFIED | provider/网络 ACK 仍属外部 |
| INV-P37-07 / §7 无损逻辑压缩 | 概率结构/计数器可能替代精确身份 | 仅承认完整索引的确定性重编码；Bloom/计数器身份权威被 HRV-022/023 拒绝；物理压缩与逻辑压缩显式分离 | p37_matrix F17..F24、gate S-02 | STRUCTURAL_VERIFIED | 当前帧布局无需逻辑重写 |
| INV-P37-08 / §10 回滚证据边界 | VALID_BYTES 易被夸大为抗回滚 | 四概念分离 + `LocalObservedHeadEvidence`；无独立信任根时完整自洽替换判 HRV-045 UNDETECTABLE；三个禁止声明令牌无生产者 | rb01..rb12、rollback 单测、gate R-16..R-18 | LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED / HOSTILE_ROLLBACK_PROTECTION_UNVERIFIED | 同 UID 全量替换无本地检测手段 |
| §4.2 文件分类 13 类 | 回收决策可能只凭文件名 | `SandboxFileClass` 13 类 + `FileReferenceRecord` 13 字段；未知/临时/V0/锁/标记恒入保留根 | rt01..rt08、rt_inventory、P37-DURABLE-FILE-REFERENCE-INVENTORY | MACHINE_OBSERVED | 无 OS 级读者注册表，读者钉选需显式声明 |
| §6.4 部分失败幂等 | 中断可能留下不可恢复状态 | 四态 NOT_STARTED/PARTIAL/COMPLETED/OUTCOME_UNKNOWN；重跑跳过已删路径，真实部分状态可收敛 | gc03/gc04/gc07、mf05..mf15、p37-gc-child 跨进程 | LOCAL_MAINTENANCE_RECOVERY_VERIFIED | SIGKILL 仅进程生命周期证据 |
| §11 维护故障点 20 项 | 故障无确定诊断 | `MaintenanceFaultPoint` 20 变体映射 HRV-049..053 与真实语义码（如 HRV-011/038） | mf01..mf20、fault table 单测、40 独立进程场景 | LOCAL_MAINTENANCE_RECOVERY_VERIFIED | 故障注入不触碰真实 fs |
| §13 F56/T32 矩阵 | 威胁与故障缺逐行证据级别 | `p37_matrix.rs` 56 故障行（1:1 HRV）+ 32 威胁行，不可诚实执行条件标 STRUCTURAL 与 blocker | p37_matrix 单测、gate S-02/S-03 | STRUCTURAL + 实测映射 | 敌对同 UID/断电类保持 BLOCKED |
| §15 独立 192-case oracle | 自检语料可能反读 Rust 输出 | stdlib `python3 -I` 独立派生 Expected；Actual 新鲜执行 cargo test、gate export、40 个 p36/p37 子进程场景与 168 探针报告；16 篡改负例全 FAIL-CLOSED | tools/durable-history-retention-oracle.py | EVIDENCE / RUNTIME_PROCESS | 语料 freeze_eligibility=BLOCKED |
| §16 Release 探针 156→168 | 新维护私有面可能被外部构造 | 新增 #157..#168 覆盖 retention/reclamation/capacity/rollback 私有模块、私有字段与不存在的无守卫/生产声明方法；168/168 独立编译、0 环境错误 | verify-independent、semantic-coverage、verify.sh | EVIDENCE | 公共 API 运行时守卫仍依赖命名测试存在性 |
| §19 冻结面与治理 | 新阶段可能重编号历史诊断/扩张声明 | HRV-001..056 连续唯一，既有 DLV/LCR/KLV/DTI/AUV 零重编号；14 digest/22-11-13-5 opcode/ABI/Spec/Rules 不变；Cargo.lock MD5 `bb48df48…` 不变、无新外部依赖；治理四计数 0、RELEASE_BLOCKED | gate S-04..S-08、29 门禁 sweep | STRUCTURAL_VERIFIED | 生产授权仍需独立阶段 |

### 41.1 P37 稳定错误码（HRV-001..056）

001..008 文件引用/保留根；009..016 回收资格；017..024 逻辑压缩/历史保持；
025..032 容量预算；033..040 恢复/ACK/重放；041..048 回滚证据；049..053 维护故障；
054..056 治理/过度声明。56 码连续唯一，与 P37-F01..F56 故障行一一对应。
`MaintenanceFaultPoint` 表把注入点映射到 HRV-049..053 族，运行时语义码（如 HRV-011/038）
在测试中分别断言。STRUCTURAL 与 RUNTIME 证据级别在 `p37_matrix.rs` 诚实区分。

### 41.2 P37 证据等级与未达成

- Gate 29 三阶段（模型合同 0 错误 / 嵌入式 33 判定：20 RUNTIME + 1 RUNTIME_PROCESS + 8 STRUCTURAL + 4 EVIDENCE /
  8 投影字节比对）EXIT=0；独立 192-case oracle：RUNTIME 138、RUNTIME_PROCESS 36、STRUCTURAL 4、EVIDENCE 14，
  failed=0，16 篡改自校验 PASS；release probe 156 → 168 全独立验证。
- 实测发现：索引帧 1 MiB 子上限（`MAX_INDEX_BYTES`）先于名义 4 MiB 快照上限绑定，单 run 物理可达快照天花板约 3 MiB；
  1000 事务/64 MiB 限制由 128 文件预算在真实运行中先触发，二者由纯评估器补证并在文档/矩阵中标注。
- 阶段裁定 `P37_LOCAL_DURABLE_HISTORY_RECLAMATION_VERIFIED` 的适用范围严格限制为：
  协作式 Linux 进程、advisory flock、受控本地沙箱内的安全物理回收、回收后重放保持与容量失败关闭。
  同 UID 敌对进程防护、真实断电、宿主文件系统崩溃、生产持久后端、外部 exactly-once、
  生产级抗回滚仍 UNVERIFIED/BLOCKED，advisory 声明上限不随本裁定扩张。

## §42 P38 跨进程读者/回收协调（Reader-Reclamation Coordination）

| source | previous gap | P38 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P38-01 受保护读取必有可验证生命周期 | 读者依赖调用方自报 pin，空 pin 集无法证明无读者 | `LocalKernelReaderGuard` 共享 flock + `VerifiedLocalReadSession`；无守卫入口恒 RQV-008 | RD-01/RD-02、gate Q-01/Q-02、probe #169/#175 | LOCAL_READER_WRITER_EXCLUSION_VERIFIED | 同 UID 敌对绕过需 OS MAC |
| INV-P38-02 读者/维护共享一个锁对象 | 读者与写者可能绑定不同 inode | 两者打开同一 `writer.lock`，fstat `(dev,inode)` 双校验，`assert_same_lock_domain` 拒绝跨域（RQV-014/031） | RD-09/RD-16、RQ-05、gate Q-04 | LOCAL_READER_WRITER_EXCLUSION_VERIFIED | advisory 只约束协议跟随者 |
| INV-P38-03 指针仅在锁内解析 | 无锁先读指针再加锁的陈旧信任窗口 | session 在 `try_lock_shared` 之后才读指针；相位令牌记录 AFTER_SHARED_LOCK<AFTER_POINTER_READ | RD-11/RD-12、RL-08、gate Q-06 | LOCAL_READER_WRITER_EXCLUSION_VERIFIED | 协议外篡改由 RQV-024 检测而非阻止 |
| INV-P38-04 维护需证明读者静止 | 空 pin 被误当静止证据 | 独占 guard 本身即静止内核证据；六谓词 `prove_reader_quiescence` 双边界取证 | RQ-01..RQ-10、gate Q-09/Q-10 | LOCAL_READER_GC_QUIESCENCE_VERIFIED | 结构闭包由门 30 与探针保证 |
| INV-P38-05 读者终止不损坏写者权威 | SIGKILL/dup 后锁生命周期无本地证据 | 内核在最后描述符关闭时释放 flock；dup 共享 open file description（RQV-035）；RL-06 单 guard 不能释放他人锁 | RL-01..RL-08、XP-06/07/08 | CONTROLLED_READER_TERMINATION_OBSERVED | SIGKILL 非断电证据（RQV-034） |
| INV-P38-06 容量压力不删受保护历史 | 读者压力可能诱发强制回收 | 非阻塞五分类延迟；RQV-046 恒为禁止路径；1MiB 索引子上限独立于锁状态 | RC-01..RC-12、gate Q-11/Q-12 | LOCAL_CAPACITY_FAILURE_VERIFIED | 无限读者导致的写者饥饿为接受的活性限制 |
| INV-P38-07 读取完成不是业务授权 | 读取可能被提升为事实/见证 | 读取面不构造受保护状态、不写文件；RR-08 断言指针与事实不变 | RR-08、gate Q-20、probe #176 | IN_MEMORY_RUNTIME_VERIFIED | 生产授权面仍 BLOCKED |
| INV-P38-08 协作安全不等于敌对隔离 | 共享锁可能被声称为敌对隔离 | RQV-053..056 与 FORBIDDEN_READER_CLAIMS 无生产者；门 30 三非声称常量为 false | rrv 单测、gate Q-23、probe #179/#180 | STRUCTURAL_VERIFIED / HOSTILE_SAME_UID_PROTECTION_UNVERIFIED | 同 UID 敌对、断电、生产线性化、分布式租约 |

### 42.1 前缀替换与诊断族

规范建议的 RRV 前缀已被 `af-spec` 运行时注册（`runtime_registration` RRV-001..006）与
`af-spec` 测试（`runtime_contracts` RCV 族）占用，全仓前缀审计后按 §12 规则替换为
**RQV**（Reader reclamation Quiescence Violation），替换说明固化在
`ReaderReclamationViolation::substituted_prefix_note` 与门 30 模型校验中。
RQV-001..056 连续唯一，与 P38-F01..F56 一一对应；32 个威胁行覆盖 §13.2 全部命名威胁。

### 42.2 证据等级与未达成

- Gate 30 三阶段（模型 0 错误 / 嵌入式 26 判定：19 RUNTIME + 1 RUNTIME_PROCESS + 4 STRUCTURAL + 2 EVIDENCE /
  8 投影字节比对）；独立 200-case oracle：RUNTIME ≥136、RUNTIME_PROCESS 54 通道发现、
  STRUCTURAL/EVIDENCE 分明，failed=0，16 篡改自校验 PASS；release probe 168 → 180 全独立验证。
- 工作区测试 2246 → 902（af-audit-runtime，新增 94：19 RD + 12 RQ + 8 RL + 8 FU + 10 RC + 16 XP + 9 RR +
  库内 rqv/kernel_reader/quiescence/matrix 单元），全量工作区回归保持 0 失败。
- 阶段裁定 `P38_LOCAL_READER_RECLAMATION_COORDINATION_VERIFIED` 仅限：协作式 Linux 进程、
  advisory 共享/独占 flock、受控本地沙箱、受控 SIGKILL、非阻塞延迟与容量失败关闭。
  同 UID 敌对隔离、生产读线性化、分布式租约、真实断电、生产权威仍 UNVERIFIED/BLOCKED，
  RELEASE_READINESS 保持 RELEASE_BLOCKED。

## §43 P39 Bootstrap 当前头读一致性闭合（Bootstrap Read Consistency Closure）

| source | previous gap | P39 implementation | test | evidence level | remaining blocker |
|---|---|---|---|---|---|
| INV-P39-01 受保护 bootstrap 必有显式一致性边界 | 当前头恢复只有无锁 `open`（BOOTSTRAP_ONLY） | `VerifiedLocalBootstrapSession` + `protected_bootstrap`；无守卫入口恒 BOV-002，admission 四态分类 | BO-16、GAP-01、gate Q-01、probe #181/#188 | STRUCTURAL_VERIFIED | 遗留无锁 open 仅保留历史契约 |
| INV-P39-02 指针/生成/快照共享同一保护观察 | 锁外读指针与生成打开存在竞态窗口 | 锁先于指针：AFTER_BOOTSTRAP_LOCK<AFTER_POINTER_READ<AFTER_GENERATION_OPEN<AFTER_SNAPSHOT_DECODE；回归 BOV-024 | BO-02、BR-05、gate Q-02/Q-03 | LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED | 协议外篡改由单调性检查捕获而非阻止 |
| INV-P39-03 bootstrap 不产生写权威 | 恢复句柄可能被当作写句柄 | V1 句柄提交仍需独立 writer guard + disk-head CAS；陈旧句柄 DTI-017；V0 无句柄 | RO-07/RO-08、GAP-05、BR-10/BR-11、gate Q-15 | LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED | 生产线性化仍 BLOCKED |
| INV-P39-04 reader 不得自建锁身份 | 缺锁时 reader 可能自创 `writer.lock` | existing-object `O_RDONLY`/无 `O_CREAT`；缺锁 BOV-009、符号链接 BOV-016、替换 BOV-010/012 | RO-04/RO-11、GAP-03/04、BR-14 | LOCAL_READONLY_LOCK_ADMISSION_VERIFIED | 敌对 unlink/recreate 只能检测不能阻止 |
| INV-P39-05 只读锁准入不要求写权限且不得无锁降级 | 权限位变化可能触发隐式回退 | 0400 仍可 LOCK_SH；000 明确 BOV-026/027；BOV-028/050 为不可达回退常量 | RO-01..RO-12、GAP-06、gate Q-08/Q-09 | LOCAL_READONLY_LOCK_ADMISSION_VERIFIED | 目录级最小权限委托属 OS 范畴 |
| INV-P39-06 返回值自包含、无原始文件逃逸 | 半程读可能在解锁后接触文件 | 仅返回不可变解码值与 receipt；无 File 访问器；guard 覆盖完整 decode，BOV-038 为拒绝常量 | BO-01/BO-15、GAP-02、RG-11 | LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED | 观察不保证未来仍为当前头（BOV-042） |
| INV-P39-07 竞争有界、无锁升级死锁 | 共享→独占升级可能自死锁，重试可能无界 | 全部 `LOCK_NB`；无 upgrade API（BOV-039）；调用方驱动的单次重试（BOV-047/049）；容量不诱发强 GC（BOV-051/052） | LV-01..LV-08、GAP-07、gate Q-19/Q-20/Q-23 | BOUNDED_NONBLOCKING_ADMISSION_VERIFIED | 无限读者下写者饥饿是接受的本地活性限制 |
| INV-P39-08 本地一致性不是敌对/生产/断电声称 | advisory 锁可能被过度声称 | BOV-053..056 与 FORBIDDEN_BOOTSTRAP_CLAIMS 无生产者；门 31 三非声称恒 false；release 恒 BLOCKED | bov 单测、gate Q-24..Q-26、probe #191/#192、LV-08 | STRUCTURAL_VERIFIED / HOSTILE_SAME_UID_PROTECTION_UNVERIFIED | 同 UID 敌对、生产线性化、断电耐用性仍 UNVERIFIED |

### 43.1 诊断族与矩阵

全仓前缀审计确认 **BOV**（Bootstrap Observation Violation）无冲突且无需替换；
BOV-001..056 连续唯一，按 §11.1 八段分组（准入/锁对象/指针读取/只读能力/竞态/
句柄生命周期/有界准入/治理），与 P39-F01..F56 一一对应；P39-T01..T32
覆盖 §12 全部命名威胁（无锁 bootstrap、指针竞态、当前头替换、生成 unlink、
解锁后解码、陈旧句柄、V0/V1 混淆、只读提权、敌对同 UID、生产线性化、断电）。

### 43.2 证据等级与未达成

- Gate 31 三阶段（模型 0 错误 / 嵌入式 26 判决：20 RUNTIME + 2 RUNTIME_PROCESS +
  3 STRUCTURAL + 1 EVIDENCE / 8 投影字节比对 8/8）；独立 208-case oracle：
  144 RUNTIME、56 RUNTIME_PROCESS、3 STRUCTURAL、5 EVIDENCE，failed=0，
  17 篡改自校验全 FAIL-CLOSED；release probe 180 → 192 全独立验证
  （183 PRIVATE_BOUNDARY + 8 RUNTIME_GUARD + 1 ENCAPSULATION）。
- af-audit-runtime 新增 71 集成测试（7 GAP + 16 BO + 12 RO + 16 BR + 8 LV + 12 RG）
  与 bov/bootstrap/matrix 库单测；受控 SIGKILL（BR-16）仅在
  `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 下执行，未授权时诚实跳过。
- 阶段裁定 `P39_LOCAL_BOOTSTRAP_READ_CONSISTENCY_VERIFIED` 仅限：协作式 Linux 进程、
  advisory 共享/独占 flock、受控本地沙箱、只读既有对象锁、非阻塞有界准入与
  disk-head CAS 防陈旧覆盖。同 UID 敌对隔离、生产读线性化、真实断电、
  生产权威后端仍 UNVERIFIED/BLOCKED，RELEASE_READINESS 保持 RELEASE_BLOCKED。

## 44. Phase P40 — Release Bootstrap Entry Closure（阶段门 32）

P40 关闭 P39 保留的最后两个无锁 `open` 成功面：两个历史 `open` 符号保留可命名性
（EBV-003），但在出现已提交指针时分别以 EBV-001（V1）/EBV-002（V0）失败关闭；
无指针沙箱仅返回不携带句柄/状态的观察性 empty/prepared 结论。权威恢复统一到
`VerifiedLocalBootstrapSession` 的单一 reader-guard 边界，结构分类下沉到无权威的
`classify_v0_static`/`classify_v1_static`。新增 EBV-001..048 诊断族与 F48/T28 矩阵。

### 44.1 四级兼容性合同与调用者迁移

| 层级 | 结论 | 证据 |
| --- | --- | --- |
| FROZEN_MACHINE_ARTIFACT（历史 JSON oracle/投影、canonical journal、hash domain） | 冻结、逐字节不变 | 历史 corpus md5 保持；Gate 32 S-03；P18–P39 门全绿 |
| HISTORICAL_TEST_EXPECTATION（历史 Rust 测试期望） | 非冻结，按 before/after 语义记录迁移 | LE/AR/DH/RP/GC/BR 等迁移；空沙箱保留观察性 open |
| UNFROZEN_RUST_API（两个 `open` 符号） | 保留签名、退役成功行为 | `tx_store.rs`/`store.rs` 仅 committed-head 改失败关闭 |
| NORMATIVE_PUBLIC_CONTRACT | 无规范合同要求无锁成功；`normative_legacy_success_contract_conflicts=0` | four-level-contracts 投影；Gate 32 机字段 |

### 44.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → remaining_blocker）

1. **Legacy bootstrap entry inventory**：gap=两个 pub `open` 可无锁返回当前头；
   impl=committed head 失败关闭、符号保留；test=LE-01..LE-08、gate Q-01/Q-02、p39 child
   `legacy-open`；level=LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED；blocker=同 UID 敌对需 OS MAC。
2. **Four-level compatibility contract**：gap=误把历史测试期望当规范；impl=合同分级与冻结面 md5；
   test=RC/frozen corpus、gate S-03；level=STRUCTURAL_VERIFIED；blocker=无本地范围阻塞。
3. **Executable legacy success counterexample**：gap=P39 gap01/br06 展示无锁成功；
   impl=同一可执行路径现在断言 EBV-001；test=BR-06、GAP-01、LE-05、gate Q-17；
   level=CONTROLLED_CHILD_RECOVERY_OBSERVED；blocker=受控子进程非生产隔离证据。
4. **Frozen contract conflict decision**：gap=潜在规范冲突；impl=审计确认 0 冲突
   （无 normative 无锁成功合同）；test=four-level-contracts 投影；level=STRUCTURAL_VERIFIED。
5. **Legacy open success retirement**：gap=无锁成功；impl=EBV-001/002 committed-head
   失败、empty/prepared 观察保留；test=LE-01..LE-16；level=LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED。
6. **Historical Rust caller migration**：gap=约 60 处测试/门/子进程/内部监督调用；
   impl=成功→protected session、腐败→static、空→保留；test=全量 1037 runtime tests；
   level=LOCAL_PROTECTED_BOOTSTRAP_VERIFIED；blocker=无。
7. **Protected recovery unification**：gap=多恢复入口；impl=所有 committed-head 成功经
   `VerifiedLocalBootstrapSession`；test=LE-09/LE-15、gate Q-03/Q-15；
   level=PROTECTED_BOOTSTRAP_SHARED_GUARD_VERIFIED。
8. **Classifier TOCTOU audit**：gap=非锁分类可能被当权威；impl=分类器仅产出观察枚举、
   权威决策须 guard 内重验；test=CT-01..CT-12、gate Q-07/Q-08；
   level=CLASSIFIER_TOCTOU_REVALIDATION_VERIFIED。
9. **Concurrent initialization**：gap=双初始化可能产生两个锁对象；impl=单 writer-lock
   身份 + try_acquire 排他；test=CI-01..CI-04、EBV-024；
   level=CONCURRENT_INITIALIZATION_LOCK_GUARD_VERIFIED。
10. **Recovery error / forbidden fallback**：gap=错误可能被映射为空/重放/提权；
    impl=五组禁止映射无成功生产者；test=ER-01..ER-07、RG-12、gate Q-09/Q-11/Q-12；
    level=RECOVERY_FALLBACK_REJECTION_VERIFIED。
11. **V0/V1 compatibility**：gap=V0 可能被隐式升级；impl=V0 显式 legacy 边界、静态分类
    无状态、V1 受 guard；test=LE-10/LE-13/LE-14、gate Q-10/Q-13/Q-14；
    level=LOCAL_LEGACY_V0_WITHOUT_INDEX_OBSERVED。
12. **Release runtime negative harness**：gap=编译探针不能替代运行时拒绝；impl=真实执行
    EBV 失败关闭与受保护成功；test=LE/CT/CI/ER/ST 共 42 个新测试、gate 17 RUNTIME +
    1 RUNTIME_PROCESS；level=LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED。
13. **Release API reachability / feature**：gap=feature/shim/wrapper 可能重开无锁路径；
    impl=无 `[features]`、无 cfg(test) 泄漏、探针 193..204 全独立编译失败；
    test=probe-204（204/204 INDEPENDENTLY_VERIFIED）、RC-01..RC-06、`--all-features` 构建；
    level=STRUCTURAL_VERIFIED。
14. **Historical compatibility / governance**：gap=证据回填与过度声称；impl=冻结面逐字节、
    EBV-046..048 非声称；test=gate S-01..S-04、tamper 17、独立 216-case oracle；
    level=STRUCTURAL_VERIFIED / HOSTILE_SAME_UID_PROTECTION_UNVERIFIED；
    blocker=敌对同 UID、生产线性化、断电耐用性仍 UNVERIFIED，RELEASE 保持 BLOCKED。

### 44.3 独立证据与机字段

- 独立 216-case Python oracle（`tools/release-bootstrap-entry-oracle.py`，stdlib-only，`python3 -I`）：
  86 RUNTIME、60 RUNTIME_PROCESS、50 STRUCTURAL、20 EVIDENCE，failed=0，17 篡改场景全
  FAIL-CLOSED；release probe 192 → 204 全独立验证（0 环境错误）。
- Gate 32 三阶段：模型 0 错误、嵌入式判决（RUNTIME/RUNTIME_PROCESS/STRUCTURAL/EVIDENCE）、
  8 投影字节比对 8/8；决定性机字段 `legacy_unguarded_protected_success_entries=0`、
  `unexplained_bootstrap_success_entries=0`、指针/生成/解码锁外成功均为 0、
  分类器写/恢复权威均 false、错误回退与 V0 升级均 REJECT、release 恒 RELEASE_BLOCKED。
- af-audit-runtime 新增 48 个测试（16 LE + 12 CT + 4 CI + 7 ER + 3 ST + 3 matrix + 3 ebv 库单测），
  运行时总量 989 → 1037，0 失败、0 警告；P18–P39 历史门与冻结语料零回归。

## §45. Phase P41 — Store Genesis Admission Closure（阶段门 33）

P41 关闭 P40 之后仍开放的**首次创建权威面**：无锁观察入口可以报告“无指针/空/预备”，
但不能授权初始化一个 store。genesis 权威只能由显式、带溯源的 `GenesisRequest` 经
`admit_fresh_genesis` 在证明命名空间真正未使用、并建立唯一稳定锁对象之后铸造
（INV-P41-01..08）。新增 56 个 GNV 诊断、F56/T32 矩阵、独立 224-case oracle 与
216 个 release probe；历史 P18–P40 冻结面零改动，`Cargo.lock` md5 不变。

### 45.1 诊断族、矩阵与权威分离

- 新前缀 `GNV` 经全仓前缀审计（27 个既有族，无 `GNV-`/裸 `GNV` 占用）后注册
  GNV-001..056，分八组：admission（001..008）、lock/identity（009..016）、
  candidate/publication（017..024）、recovery/ACK（025..032）、replay/conflict
  （033..040）、legacy/classification（041..048）、sandbox/resource（049..053）、
  governance（054..056）。
- `ObservedStoreHint` / `GenesisMaterialObservation` 为**观察面**：
  `grants_genesis_authority()` 恒为 false，类型上无法持有句柄/受保护状态/锁身份。
- `VerifiedFreshNamespace` / `GenesisAdmission` 为**密封权威**：构造器 `pub(crate)`，
  无任何从观察 hint 的转换；溯源令牌 `TEST_ONLY_VERIFIED_FRESH_NAMESPACE`。
- F56 故障行 1:1 映射每个 GNV，T32 威胁行覆盖 §15.2 攻击面；治理行为非声称
  （GNV-054..056）。

### 45.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → blocker）

1. **Genesis entry / observation separation**：gap=空观察被当作初始化许可（GAP-01）；
   impl=观察/权威两平面分离、未知材料 GNV-007 阻断；test=GAP-01、SC-01..09、
   probe 205..216；level=IN_MEMORY_RUNTIME_VERIFIED。
2. **Fresh namespace admission**：gap=缺失密封 fresh 令牌（GAP-04）；
   impl=`admit_fresh_genesis` 材料检查 + O_EXCL 锁后复检（TOCTOU 闭合）；
   test=GAP-03/04、LK-05、FI-01/02；level=LOCAL_GENESIS_ADMISSION_VERIFIED。
3. **Stable lock object (O_EXCL + held flock)**：gap=两个初始化者建立不同锁
   （GAP-02/07）；impl=`create_new(true)` 首创建 + `LOCK_EX|NB` flock +
   `(dev,inode)` 校验、释放不删锁（GNV-016）；test=LK-01..LK-14、GI-07；
   level=LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED。
4. **Atomic genesis publication**：gap=身份与权威状态分多次发布（GAP-05）；
   impl=store/genesis/owner/epoch + 空索引 + 指针绑定进单个 gen-1 V1 快照，复用
   P33/P36 提交流程；test=happy-path、FI 全 20 屏障；
   level=LOCAL_GENESIS_PUBLICATION_OBSERVED。
5. **ACK boundary**：gap=同步前返回成功 ACK、缺 ACK 被当作未应用（GAP-06）；
   impl=最终 root dir-sync 后才 `GENESIS_ACK_RETURNED`，`AfterSyncBeforeGenesisAck`
   建模 ACK 未知（GNV-032/030）；test=GI-08、FI-20、子进程 fault；
   level=LOCAL_GENESIS_ACK_ORDERING_VERIFIED。
6. **Partial genesis recovery**：gap=中断初始化被重建为新空 store（GAP-03）；
   impl=十态 `GenesisPhase` 分类、七项禁止推断（GNV-026..031/043）、20 故障屏障；
   test=FI-01..20、CG-01..08、GI-10；
   level=LOCAL_GENESIS_RECOVERY_OBSERVED / CONTROLLED_GENESIS_CHILD_RECOVERY_OBSERVED。
7. **Replay / conflict**：gap=同 store 二次 genesis、同身份异材料（INV-06）；
   impl=`replay_genesis` 比对 gen-1 绑定请求身份，幂等返回同一 genesis（GNV-039），
   异材料 GNV-034、异请求 GNV-036；test=GI-01..GI-16、CG-10..12；
   level=LOCAL_GENESIS_REPLAY_VERIFIED。
8. **Concurrent initialization**：gap=并发双初始化；impl=O_EXCL + flock 排除 +
   锁下复检；test=GAP-02、LK-02/14、GI-05、子进程 hold-lock；
   level=LOCAL_CONCURRENT_INITIALIZER_EXCLUSION_VERIFIED。
9. **Legacy V0/V1 boundary**：gap=历史恢复被伪造为 genesis（GAP-08）；
   impl=`StoreProvenance` 区分 NEWLY_VERIFIED_GENESIS / EXISTING_VALID_LEGACY /
   LEGACY_V0_READ_ONLY / CORRUPTED，不迁移 V0、不造空索引（GNV-041..044）；
   test=GI-14、LC-* ；level=LEGACY_HISTORY_BOUNDARY_VERIFIED。
10. **Sandbox / resource / governance**：gap=路径逃逸、容量失败仍回 ACK、过度声称；
    impl=canonicalize + `ensure_within`、符号链接 GNV-006、容量无成功 ACK（GNV-053）、
    本地 genesis 非生产信任（GNV-054..056）；test=SC-01..09、LC-budget；
    level=STRUCTURAL_VERIFIED / HOSTILE_GENESIS_TAMPERING_UNVERIFIED。

### 45.3 独立证据、门 33 与对账

- 独立 224-case Python oracle（`tools/store-genesis-admission-oracle.py`，stdlib-only，
  `python3 -I`）：140 RUNTIME、56 RUNTIME_PROCESS、12 STRUCTURAL、16 EVIDENCE，
  failed=0，18 篡改场景全 FAIL-CLOSED（tamper_self_check=PASS）。
- release probe 204 → 216（新增 205..216），全独立编译失败、0 环境错误；密封类型无
  公共构造器、私有发布/锁步骤对外不可达。
- 门 33 三阶段：模型 0 错误、嵌入式判决（RUNTIME/RUNTIME_PROCESS/STRUCTURAL/EVIDENCE）、
  8 投影字节比对 8/8；决定性机字段 `empty_observation_grants_genesis_authority=false`、
  未批准 genesis 成功=0、重复 genesis=0、partial-fresh 推断=0、legacy 伪造=0、
  hostile/power-loss 验证均 false、release 恒 RELEASE_BLOCKED。
- P40 对账（`AF-PHASE-P40-FINAL-EVIDENCE-ADDENDUM@1`）：实际 HEAD 为 40 字符
  `af141ea…c79cc327`，P40 manifest 的 41 字符值是插入一个 `4` 的誊抄错误、无历史变更；
  gate-32 实为 23 个唯一判决（打印的 runtime=17 是 RUNTIME+PROCESS 合并口径，重复计入
  Q-17）；P40 oracle 合并 runtime 146 < 建议 152 登记为
  RECOMMENDED_RUNTIME_COVERAGE_SHORTFALL，未改任何历史用例。
- af-audit-runtime 新增 64 个测试（9 entry + 13 lock + 15 identity + 4 fault +
  6 legacy + 9 sandbox + 5 partial + 3 GNV 库单测 + 3 matrix 库单测，部分跨文件计数），
  P18–P40 历史门与冻结语料零回归；真实 SIGKILL 仍由 `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
  显式门控，未启用时诚实 skip。

## §46. Phase P42 — Genesis Authority Continuity Closure（阶段门 34）

P42 把 P41 已闭合的**首次创建权威**连接到普通受保护事务运行时，而不重建 store、不新建
第二套事务索引/提交指针/hash 链/permit 账本/受保护状态（INV-P42-01..08）。新增 56 个 GHV
诊断、F56/T32 矩阵、密封 `VerifiedGenesisHandoff`、generation-1 不可回收保留根与
proof-bound 重放；P33–P41 冻结面零改动，`Cargo.lock` md5 不变，release 恒为
`RELEASE_BLOCKED`。

### 46.1 诊断族、密封能力与权威分离

- 新前缀 `GHV` 经全仓前缀审计（28 个既有族，无 `GHV-`/裸 `GHV` 占用）后注册
  GHV-001..056，分八组：first-commit/legacy-bypass（001..008）、handoff/identity
  （009..016）、lineage/retention-root（017..024）、GC/replay-continuity
  （025..032）、partial-resolution（033..040）、ACK/receipt/cross-process
  （041..046）、sandbox/compatibility（047..052）、governance/overclaim
  （053..056）。历史 GNV/EBV/BOV 编号保持不变。
- 观察面（`inspect_materials`、静态分类器、legacy `admit`）无法铸造 handoff：
  `VerifiedGenesisHandoff` 构造器 `pub(crate)`，无从观察 verdict 的转换（GHV-008，
  release probe 217/219）。
- legacy V1/V0 `admit` + kernel guard 的首提交路径确认可达（GAP-P42-01/02/03），
  但被限制在 legacy 平面：其 gen-1 身份无法由任何合法 `GenesisRequest` 派生，
  handoff 以 GHV-015（V0 另加 GHV-013）拒绝；genesis 平面
  `new_store_commit_without_genesis_authority = 0`。

### 46.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → blocker）

1. **First commit reachability**：gap=legacy admit 无 genesis 首提交（GAP-01/02）；
   impl=调用图审计 + genesis 平面密封 handoff 唯一入口；test=gap01..08、HO-*；
   level=LOCAL_FIRST_COMMIT_AUTHORITY_VERIFIED。
2. **Sealed handoff**：gap=P41 genesis 与事务运行时无源码连接（EA-01）；
   impl=P39 protected bootstrap（共享读者锁、lock-before-read）+ `verify_genesis_lineage`
   双平面交叉校验后铸造密封令牌，读者锁在写者锁前释放；test=HO-01..16；
   level=LOCAL_GENESIS_HANDOFF_VERIFIED。
3. **Store/lock identity continuity**：gap=handoff 重生成身份（GAP-05）；
   impl=store/genesis/lock `(dev,inode)` 提交前后复检，复用同一 live handle 与
   `writer.lock`（GHV-010/011/021）；test=ho06、gl12、跨进程链；
   level=LOCAL_GENESIS_HANDOFF_VERIFIED。
4. **Lineage storage（Plan A）**：gap=每快照携带 lineage 需改冻结 V1 编码；
   impl=保留不可回收的 generation-1 证明，拒绝 Plan B 格式扩展（GHV-023）；
   test=lineage-storage-decision、ho05；level=LOCAL_GENESIS_LINEAGE_PRESERVED。
5. **Retention root / GC double check**：gap=P37 计划可把 gen-1 判为可回收
   （GAP-06）；impl=`guard_plan_for_genesis` 计划时剥离 + `assert_genesis_unlink_safe`
   unlink 时拒绝（GHV-018/025/029），复用 P37 引擎、不建第二套 GC；test=GL-01..16；
   level=LOCAL_GC_SAFE_GENESIS_REPLAY_VERIFIED。
6. **GC-safe replay**：gap=P41 replay 绑定移动头（GHV-027）；
   impl=`replay_genesis_lineage` 直读保留的 gen-1，独立于业务头与已回收中间代；
   test=gl07、gl08、rc03；level=LOCAL_GC_SAFE_GENESIS_REPLAY_VERIFIED。
7. **Partial forward resolution**：gap=部分 genesis 被当作 fresh（GAP-07）；
   impl=八态 `GenesisResolutionVerdict`，仅 durable-complete 可经幂等 replay 安全续作，
   其余 fail-closed（GHV-033..040），无删除/重置/伪造；test=PG-01..16；
   level=LOCAL_PARTIAL_GENESIS_RESOLUTION_VERIFIED。
8. **ACK / receipt separation**：gap=genesis 收据被映射为业务提交收据（GAP-08）；
   impl=`LocalGenesisReceipt`（gen-1）与 `DurableTransactionReceipt`（gen-2..N）类型分离，
   五项禁止推断（GHV-041..044）；test=gap08、rc01..06、ho09；
   level=IN_MEMORY_RUNTIME_VERIFIED。
9. **Cross-process E2E**：gap=跨进程身份漂移；impl=`p42-handoff-child` 四进程
   A-genesis → B-handoff/commit → C-reopen/GC/query → D-reopen/replay，同一 genesis
   身份贯穿；test=xp_process_a_b_c_d、HO/GL 跨进程；
   level=LOCAL_CROSS_PROCESS_HANDOFF_OBSERVED。
10. **Sandbox / compatibility / governance**：gap=过度声称与隐式迁移；
    impl=canonicalize + `ensure_within`、V0/V1 隐式迁移拒绝（GHV-050/051）、容量压力
    不删证明（GHV-052）、本地连续性非生产/非断电/非敌对隔离（GHV-053..056）；
    test=SC-*、gl13；level=STRUCTURAL_VERIFIED / HOSTILE/POWER 非声称。

### 46.3 独立证据、门 34 与对账

- 独立 232-case Python oracle（`tools/genesis-authority-continuity-oracle.py`，stdlib-only，
  `python3 -I`）：144 RUNTIME、64 RUNTIME_PROCESS、12 EVIDENCE、12 STRUCTURAL，
  failed=0，20 篡改场景全 FAIL-CLOSED（tamper_self_check=PASS）。RUNTIME 引用六个真实
  cargo 测试二进制，PROCESS 为 64 个独立 `p42-handoff-child` 进程，各自独立 case id/输入/断言。
- release probe 216 → 228（新增 217..228），全独立编译失败、0 环境错误；覆盖密封 handoff/
  lineage 私有字段、私有构造器、reclamation 计划伪造、genesis 收据伪造与生产过度声称方法缺失。
- 门 34 三阶段（`genesis-authority-continuity-closure`）：模型 0 错误、嵌入式判决
  （RUNTIME/RUNTIME_PROCESS/STRUCTURAL/EVIDENCE，failed=0）、8 投影字节比对 8/8；决定性机字段
  `new_store_commit_without_genesis_authority=0`、`genesis_only_root_reclaimable=false`、
  `partial_genesis_inferred_fresh=false`、genesis/business 重复事实与 permit 重放均 0、
  cross-process 身份连续=true、hostile/power-loss/production 验证均 false、release 恒
  RELEASE_BLOCKED。
- gate sweep 动态枚举派发表：1 aggregate + 33 specialized，全 PASS；P41 门 33 与八个历史
  oracle 语料、`spec/conformance/suites.json` 保持字节不变，冻结 opcode/domain/journal 计数
  （13/14/22）与 GNV 56、EBV 48、BOV 56 不漂移。
- P41 基线在写任何 P42 代码前重新实测：runtime 1104/0、workspace 2542/0、门 33 26 判决
  0 失败、224 oracle 0 失败、216 probe 全验证、12 个 rc 标记全 0（详见
  `AF-PHASE-P41-FINAL-EVIDENCE-ADDENDUM@1`）。真实 SIGKILL 仍由
  `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 门控，未启用时记录 NOT_RUN 而非伪造终止证据。


## §47. Phase P43 — Global Store Authority Enforcement（阶段门 35）

### 47.1 不变量与诊断

P43 将"受保护写入必须由经验证 genesis 谱系铸造的密封 `VerifiedLocalStoreAuthority` 授权"
提升为统一、无旁路的全局约束：

- INV-P43-01 新受保护 Store 的任何受保护写入都必须携带密封本地存储权威；
- INV-P43-02 写入器锁只证明协作排他，不证明存储权威（GAV-024）；
- INV-P43-03 每次受保护提交都重新验证 genesis 谱系，无首次提交豁免；
- INV-P43-04 唯一 genesis 证明 generation 1 为永久保留根，任何可达维护入口均不可回收；
- INV-P43-05 无 genesis 的恢复失败关闭，ACK UNKNOWN 永不推断为 NOT_APPLIED；
- INV-P43-06 本地强制不构成敌对同 UID 隔离、生产权威或断电耐久性。

新增纯增量诊断族 GAV-001..056（八组：legacy 首提交旁路、提交权威 genesis、
锁/存储/盘头、genesis 保留/原始 GC、恢复/重放/ACK、兼容/发布可达、沙箱/证据、治理过度声称），
F56/T32 矩阵见 `p43_matrix.rs`，每行带真实测试与 oracle 引用。

### 47.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → remaining_blocker）

- 全局受保护写入面：`durable/tx_store.rs`、`durable/store.rs` → 旧 guard-only 提交可在无 genesis
  时发布事实 → 守卫入口恒失败（GAV-001/GAV-002，零 I/O），唯一成功入口
  `commit_with_local_store_authority` → `p43_write_authority` WA-01..16、
  `p43_legacy_compatibility` LC-01..12 → LOCAL_RUNTIME_AUTHORITY_VERIFIED → 无本地阻塞。
- 后续提交谱系：`durable/authority.rs` 每次提交重验根/存储/锁/盘头/gen-1 证明 →
  陈旧句柄在 P36 CAS 前被 GAV-020 拒绝 → `p36_disk_head_cas`、`p39_counterexamples`、
  gate35 R-06 → LOCAL_RUNTIME_AUTHORITY_VERIFIED。
- 不可旁路 genesis 保留：`durable/reclamation.rs` 引擎内部在 plan 排除 gen-1、execute 拒绝
  包含 gen-1 的计划（GAV-025/026），P42 调用方包装保留为纵深防御 →
  `p43_raw_gc` GA-01..12、`p37_reclamation/retention/maintenance_faults` →
  LOCAL_GC_ROOT_PROTECTION_VERIFIED。
- 历史兼容：V0/V1 历史头仅能经 TEST_ONLY `publish_historical_*_fixture` 构造，读取受限、
  隐式迁移被拒（GAV-044/045）→ `p41_legacy_compat`、`p43_legacy_compatibility`、
  嵌入式 prototype/kernel 门 → LOCAL_LEGACY_COMPATIBILITY_VERIFIED。
- 跨进程：`p36-tx-child` 独立进程先发布确定性 genesis 再经密封权威提交，业务事实自
  generation 2 起；GC 后 gen-1 保留 → `p36_process_stale_state`、gate35 R-09/R-10 →
  LOCAL_CROSS_PROCESS_AUTHORITY_OBSERVED；受控终止仍由 `AF_P34_ENABLE_CRASH_EXPERIMENT` 门控。

### 47.3 独立证据、门 35 与治理

- 独立 240-case Python oracle（`tools/global-store-authority-oracle.py`，stdlib-only，
  `python3 -I`）：168 RUNTIME、64 RUNTIME_PROCESS、4 EVIDENCE、4 STRUCTURAL，全 PASS；
  `--self-check` 篡改模式翻转 76 个判决为 FAIL（FAIL-CLOSED）。
- release probe 228 → 240（新增 229..240），240/240 独立编译失败、0 环境错误；
  报告 `tools/release-probe/release-independent-probe-240.json` 记录 `p43_probe_count=12`。
- 门 35（`global-store-authority-closure`）三阶段：模型 0 错误、17 嵌入式判决 0 失败
  （8 RUNTIME、2 RUNTIME_PROCESS、6 STRUCTURAL、1 EVIDENCE）、8 投影字节比对 8/8、
  release 恒 RELEASE_BLOCKED。
- gate sweep 动态枚举派发表：1 aggregate + 34 specialized 全 PASS；全部历史 oracle 语料、
  `spec/conformance/suites.json`、Cargo.lock（md5 bb48df48…f0f0）与冻结计数保持不变；
  MSRV 维持 1.89，运行时依赖零新增。
- 治理非声称：GAV-054/055/056 与 `wa16` 明确本地强制不等于生产权威、断电耐久性或
  敌对同 UID 防护；详见 `AF-PHASE-P43-FINAL-EVIDENCE-ADDENDUM@1`。

## §48. Phase P44 — Release Mutation Surface Closure（阶段门 36）

### 48.1 不变量与诊断

P44 关闭"持久 Store 文件的创建、替换、删除必须经过权威分类入口"这一全局突变面：

- INV-P44-01 TEST_ONLY/fixture/internal 命名与文档标签不是访问控制；
- INV-P44-02 普通 Release 依赖不得创建、替换或修改受保护 Store 的持久文件，
  release_reachable_v0/v1_fixture_mutators 恒为 0；
- INV-P44-03 每个 Release 可达持久突变入口必须属于明确权威类
  （AUTHORIZED_GENESIS / AUTHORIZED_PROTECTED_COMMIT / AUTHORIZED_MAINTENANCE /
  AUTHORIZED_OWNED_CLEANUP / NON_MUTATING_OBSERVATION / TEST_ONLY_NON_RELEASE），
  无分类突变入口恒为 0；
- INV-P44-04 合法 V0/V1 快照字节与正确 SHA-256 摘要本身不构成 genesis 或写入权威；
- INV-P44-05 历史 fixture 不能被提升为 VerifiedGenesisHandoff 或密封 Store 权威；
- INV-P44-06 cleanup 资格不能覆盖 commit/GC 权威，V1 谱系存储的 gen-1 证明与当前 head
  在 owned cleanup 中永久保留；
- INV-P44-07 历史 V0/V1 fixture 仅在隔离测试边界可复现，发布库无文件写入配方；
- INV-P44-08 未经授权的突变对 commit pointer、generation、事务索引、permit 消耗历史与
  receipt 历史零副作用；
- INV-P44-09 本地 provenance 与协作锁不构成生产来源认证，敌对同 UID 全文件替换仍超出信任边界；
- INV-P44-10 本地 provenance 不是抗恶意回滚证明，release 维持 RELEASE_BLOCKED。

新增纯增量诊断族 MSV-001..056（八组：fixture 发布暴露、未授权快照/指针、
突变权威分类、Store provenance/身份、cleanup/回收、cargo feature/API 可达性、
证据/兼容、治理过度声称），F56/T32 矩阵见 `p44_matrix.rs`，每行至少带一个
真实运行时或编译证据通道。

### 48.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → remaining_blocker）

- fixture 发布暴露：P43 的两个 `publish_historical_*_fixture` 实为 `pub` 无 cfg 守卫的
  持久写入器，外部分离 crate 三 profile 均可编译执行（BEFORE 证据）→ 删除库内方法、
  纯字节编码移至 `durable::legacy_format`（无任何 fs token）、唯一写入配方移入
  `publish=false` 的独立 `af-audit-runtime-testkit`，运行时仅 dev-dependency 引用、
  绝不 re-export → 外部 harness FE-01..FE-12（18 负例 + 3 正例，own-span
  E0599/E0624/E0433）、强化版 LC-11、MU-07..MU-10 →
  EXTERNAL_COMPILE_ISOLATION_VERIFIED / LOCAL_FIXTURE_REPRODUCIBILITY_VERIFIED。
- 全局突变清点：65 个生产 fs 突变调用点逐一分类，删除路径仅 3 个家族（维护引擎、
  owned cleanup、crash cleanup），生产 durable 代码无 hard_link/symlink 创建/
  set_permissions/目录删除 → `p44_mutation_surface` MU-16 结构零核算、
  gate36 模型校验 → STRUCTURAL_VERIFIED。
- genesis 与受保护提交：O_EXCL + flock 的 genesis 发布与密封权威提交保持唯一成功路径，
  第二次 genesis、外来 head、fixture 覆盖（DLV-036）均失败关闭 →
  PV-11/12、MU-09/10、gate36 R-02/P-01 → LOCAL_RUNTIME_MUTATION_REJECTION_VERIFIED。
- cleanup 边界：`safe_cleanup` 按 gen-1 magic 区分 V1 谱系与 V0 遗留布局，V1 存储
  永久保留 gen-1 与 pointer head，V0 保留 P33 全清理语义；crash cleanup 增加 symlink
  失败关闭 → DL-01..DL-08、CU 回归、gate36 R-05/R-06/R-07 →
  LOCAL_GC_CLEANUP_BOUNDARY_VERIFIED。
- provenance：fixture 字节分类为 LegacyV0ReadOnly/ExistingValidLegacyV1Store，
  伪造身份、指针不一致、跨命名空间复制、隐式迁移全部不能获得权威 →
  PV-01..PV-16 → LOCAL_STORE_PROVENANCE_CLASSIFICATION_VERIFIED。
- 跨进程：`p42-handoff-child` 独立进程五角色正链与负链（legacy GAV-001、wrong-handoff
  GHV、fixture 不提升、二次 genesis 拒绝），SIGKILL 无门控时诚实记录 NOT_RUN →
  XP-01..XP-07、gate36 P-01/P-02 → LOCAL_CROSS_PROCESS_MUTATION_OBSERVED。

### 48.3 独立证据、门 36 与治理

- 独立 248-case Python oracle（`tools/release-mutation-surface-oracle.py`，stdlib-only，
  `python3 -I`）：172 RUNTIME、68 RUNTIME_PROCESS、4 EVIDENCE、4 STRUCTURAL，全 PASS；
  `--self-check` 遍历 24 类篡改，每类至少翻转一个判决为 FAIL（FAIL-CLOSED）。
- release probe 240 → 252（新增 241..252），252/252 独立编译失败、0 环境错误，
  每条带自身 span；报告 `tools/release-probe/release-independent-probe-252.json`
  记录 `p44_probe_count=12`。
- 门 36（`release-mutation-surface-closure`）三阶段：模型 0 错误、17 嵌入式判决 0 失败
  （8 RUNTIME、2 RUNTIME_PROCESS、6 STRUCTURAL、1 EVIDENCE）、8 投影字节比对 8/8、
  release 恒 RELEASE_BLOCKED。
- gate sweep 动态枚举：1 aggregate + 35 specialized 全 PASS；P18..P43 历史 oracle 语料、
  `spec/conformance/suites.json` 与冻结计数保持字节不变；MSRV 维持 1.89；
  Cargo.lock 仅新增一个内部 `publish=false` 包，无注册表依赖变化。
- 治理非声称：MSV-054/055/056 明确本地协作检查不等于敌对同 UID 防护、生产耐久权威或
  断电/宿主崩溃耐久性；详见 `phase-spec-p44-release-mutation-surface-report.md` 与
  `AF-PHASE-P43-FINAL-EVIDENCE-ADDENDUM-2-P44.md`。

## §49. Phase P45 — Cleanup Provenance Closure（阶段门 37）

### 49.1 不变量与诊断

P45 关闭"来源不明、部分初始化或损坏的 Store 被误判为可宽松清理的遗留布局"这一缺口：

- INV-P45-01 文件名、gen-1 存在性、magic 字节、owner 字符串或 pointer 单独均不构成清理资格；
- INV-P45-02 格式识别失败恒为 UNKNOWN/CORRUPTED，九类分类中仅三类授权清理，其余失败关闭且零删除；
- INV-P45-03 cleanup 权威与 Store 写入权威、kernel guard、reclamation plan、recovery cleanup、
  testkit builder 为互不替代的能力；
- INV-P45-04 受保护文件的每次 unlink 前必须重验当前文件与父目录 `(device, inode)` 身份；
- INV-P45-05 路径字符串、打开文件描述与父目录是不同身份，symlink/hardlink 别名不得绕过保护；
- INV-P45-06 cleanup 不能销毁唯一恢复证据（genesis 证明、当前 head、receipt、UNKNOWN recovery、
  pending transaction 材料）；
- INV-P45-07 `publish=false` 的 testkit 不是 release 正常依赖，构建图声明不得被扩张解释；
- INV-P45-08 机器证据不得自相矛盾，CLOSED 与未分类条目不可共存；
- INV-P45-09 本地 provenance 与协作锁不构成生产权威或敌对同 UID 隔离，release 维持 RELEASE_BLOCKED。

新增纯增量诊断族 CPV-001..056（八组：cleanup entry/authority、store provenance、
genesis/legacy 分类、path/file identity、retention/unlink、recovery/cross-process、
evidence/dependency、governance），与 P29 的 PCV 前缀不同序、无碰撞；F56/T32 矩阵见
`p45_matrix.rs`，每行带真实运行时/进程/结构证据。DLV 词汇保持钉在 DLV-001..048，
CPV 经元组变体 `CleanupProvenanceEntry(CPV)` 透传编码。

### 49.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → remaining_blocker）

- 九类 provenance 分类：P44 的 magic-only 谱系判断对截断、magic-only、摘要损坏、身份冲突均误开
  V0 宽清理 → `durable/provenance.rs` 全帧解码（magic/version/store identity/payload digest）+
  pointer/owner/候选文件/严格命名多输入分类，`durable/snapshot.rs` 新增 `is_v0_snapshot` →
  `p45_cleanup_provenance` PC-01..PC-20（含逐案零删除前后快照断言）→
  LOCAL_PROVENANCE_CLASSIFICATION_VERIFIED / LOCAL_CLEANUP_FAILURE_CLOSED。
- 失败关闭 cleanup：`safe_cleanup` 先过 provenance 门，未授权类返回 CPV 且不触碰目录项；
  空目录重复清理保持幂等 no-op；P33 合法 V0 宽清理合同对有效帧逐字节保留（显式
  `P45-CLEANUP-PROVENANCE-DECISION`，dl04/dl05 收紧为 CPV-018/CPV-010）→
  PC/DL/CU 回归 → LOCAL_CLEANUP_FAILURE_CLOSED。
- 文件/目录身份：新增 `durable/identity.rs`（lstat `(dev,ino)`、`PlannedIdentity`、
  `revalidate_candidate`），维护引擎在 plan 时捕获 `planned_identities`、execute unlink 前比对，
  漂移映射 HRV-011（CPV-036 交叉引用）→ `p45_identity_revalidation` UB-01..UB-12 →
  LOCAL_FILE_IDENTITY_REVALIDATION_OBSERVED；敌对同 UID 竞争仍为 CPV-054 非声称。
- 权威分离：guard 不能删 head、cleanup 不能动 pointer、外店计划、recovery allowlist、
  testkit DLV-036 覆盖保护各成独立负例 → `p45_cleanup_authority` CA-01..CA-08 →
  LOCAL_CLEANUP_FAILURE_CLOSED。
- 跨进程：新增独立 `p45-cleanup-child`（classify/cleanup/identity 子命令），监督侧
  XP45-01..07 发射 17 字段运行级观察台账（6 次独立启动、6 场景、6 输入摘要、不同 PID），
  SIGKILL 无门控诚实 NOT_RUN → LOCAL_CROSS_PROCESS_CLEANUP_OBSERVED。

### 49.3 独立证据、门 37 与治理

- 独立 256-case Python oracle（`tools/cleanup-provenance-oracle.py`，stdlib-only，`python3 -I`）：
  184 RUNTIME、64 RUNTIME_PROCESS、4 EVIDENCE、4 STRUCTURAL 全 PASS；`--self-check` 遍历
  24 类篡改，每类至少翻转一个判决。
- release probe 252 → 264（新增 253..264，覆盖私有模块/字段、伪造身份、不存在的绕过入口、
  testkit 解析失败），264/264 独立编译失败、0 环境错误；报告新增 `p45_probe_count=12`。
- 门 37（`cleanup-provenance-closure`）三阶段：模型 0 错误、18 嵌入式判决 0 失败
  （10 RUNTIME、3 RUNTIME_PROCESS、2 EVIDENCE、3 STRUCTURAL）、8 投影字节比对 8/8、
  release 恒 RELEASE_BLOCKED；gate sweep 动态枚举变为 1 aggregate + 36 specialized 全 PASS。
- EA-01..04 证据合同全部机器闭合：gate-36 库存投影升级为全派生 v2（45 真实调用点/11 文件/
  0 未分类/CLOSED 派生），gate-35 投影世代归档并记录单字段 diff，进程证据按 run 去重，
  testkit 边类型由 cargo metadata 机器核验；31 个历史 oracle 语料保持字节不变。
- 治理非声称：CPV-054/055/056 保持敌对同 UID、生产耐久权威、断电耐久性的阻断状态；
  MSRV 1.89、冻结计数（14 digest domains/22 journal events/11 runtime commands）、
  DLV-001..048 编号与 ABI 775 均未变化。

## 50. P46 突变线性化与逐案证据溯源（AF-PHASE-P46-EXECUTION@1）

### 50.1 不变量与诊断

- 新诊断族 `CMV-001..056`（`src/cmv.rs`，前缀审计全库无冲突，DLV 词表仍固定 001..048，
  经 `DLV::CleanupMutationEntry` 元组变体承载）：001..008 证据溯源、009..016 突变可达性、
  017..024 cleanup/commit 互斥、025..032 文件身份/相位、033..040 no-op 结果语义、
  041..048 跨进程恢复、049..053 兼容/注册、054..056 治理非声称。
- 统一互斥域（INV-P46-01/02）：新增 `durable/exclusion.rs` 的 `CleanupExclusionGuard`，
  在任何目录枚举前对稳定 `writer.lock` 做非阻塞独占 `flock`；commit（`LocalKernelWriterGuard`）、
  genesis（`GenesisLockGuard`）、维护（`LocalHistoryMaintenance`）与 cleanup 共享同一锁对象，
  竞争 → CMV-017 延迟且零突变；锁对象缺失 → 显式 `AbsentNoCooperativeWriter` 观察、不创建文件。
- 结果语义（INV-P46-06）：`CleanupOutcomeKind` 区分 `NO_CANDIDATES` 与 `CLEANUP_COMPLETED`，
  延迟/拒绝走 `Err(CMV/CPV/DLV)`；outcome 类型在结构上没有 store-health/recovery 访问器。

### 50.2 各项覆盖（source → gap → implementation → actual_test → evidence_level → remaining_blocker）

- P45 证据缺口（P0-C）→ 256 个 P45 oracle case 只有统一 detail、64 个 process 标签仅对应
  6 次真实启动 → `tools/p45-oracle-provenance-addendum.py` 生成 16 字段逐案绑定（107 RUNTIME_TEST、
  85 MACHINE_EVIDENCE、32 台账启动、24 进程内共享、8 台账工件、0 不可验证），EV-01..12 机器校验、
  7 类篡改自检全失败关闭 → `p46_evidence_provenance` EV-01..12 + gate-38 →
  MACHINE_EVIDENCE_PROVENANCE_VERIFIED → none（语料保持 append-only）。
- 锁域缺口（P0-A）→ P45 cleanup 不进入内核锁 → `safe_cleanup_linearized` 先取
  `CleanupExclusionGuard` 再枚举，旧 `safe_cleanup` 仅作委托包装（无锁旁路消失，CA-01/dl08/dl09/dl12
  记录 before/after 合同）→ `p46_cleanup_commit_linearization` CL-01..16、
  `p46_noop_semantics` NV-01..12 → LOCAL_MUTATION_LINEARIZATION_OBSERVED →
  敌对同 UID 替换仍为 CMV-054 非声称。
- 每操作突变审计（P0-B）→ 文件级 NON_MUTATING 标签可能掩盖写操作 → gate-38 逐行扫描器将
  63 个生产 token 站点分类为 42 REAL_MUTATION/9 LOCK_PROBE/5 IMPORT/3 COMMENT/4 STRING_LITERAL，
  0 未分类、0 未解释；bootstrap/inventory/quiescence 三处 P0-B 命中逐一解释 →
  `p46_mutation_reachability` MR-01..14 → MACHINE_EVIDENCE → none（动态分发/宏路径限制已登记）。
- 跨进程竞争 → `p46-mutation-race-child`（writer-hold/cleanup-hold/cleanup-once 固定角色 +
  确定性相位屏障，无通用执行器）→ `p46_cross_process_race` XP46-01..18，v2 台账分表记录
  25 次真实独立启动（`launches[]`，20 字段，含原始 stdout/stderr 字节与可复算 SHA-256、
  RAW_VERIFIED）与 26 条逻辑断言（`assertions[]`，10 字段，经稳定 launch_id 引用），
  25 场景、25 输入摘要、10 条共享引用/9 个共享组，SIGKILL 无门控保持 NOT_RUN →
  LOCAL_CROSS_PROCESS_RACE_OBSERVED → none-within-cooperative-scope。
  （R1 修复：v1 台账把 XP46-17 的单次启动按两条 run_id 计成 26 次启动，原件已 append-only
  归档于 `p46-repair-logs/archive-pre-repair/`。）

### 50.3 独立证据、门 38 与治理

- 独立 264-case Python oracle（`tools/mutation-linearization-evidence-oracle.py`，stdlib-only，
  `python3 -I`，v2 schema）：204 RUNTIME、14 RUNTIME_TEST、25 RUNTIME_PROCESS、
  7 MACHINE_EVIDENCE、10 EVIDENCE、4 STRUCTURAL 全 PASS，非进程判定 239 ≥ 160；
  `--self-check` 28 类篡改每类至少翻转一个判决（无回退）。R2 修复：E/H 组原 52 个
  RUNTIME_PROCESS 标签中仅 25 个有真实子进程直接绑定，其余 27 个按真实证据等级诚实降级
  （14 RUNTIME_TEST、7 MACHINE_EVIDENCE、6 EVIDENCE），逐案链
  case → assertion → launch 写入 `p46-oracle-execution-bindings.v2.json`，
  unresolved=0；`tools/p46-evidence-binding-validator.py` 独立复算并含 14 类负例
  （6 类 R1 计数伪造 + 7 类 R2 绑定伪造 + 1 类 R3 文字越界），全部 fail-closed，
  负例运行在临时影子树中，哈希守卫证明不写穿仓库。
- release probe 264 → 276（新增 265..276：伪造 guard/outcome、私有模块路径、crate-private
  构造器、虚构 CMV/矩阵项、私有字段读取），276/276 独立编译失败、0 环境错误，
  报告新增 `p46_probe_count=12`。
- 门 38（`mutation-linearization-evidence-closure`）三阶段：模型 0 错误（15 检查组、21 个决定性
  字段）、18 嵌入式判决 0 失败（10 RUNTIME、3 RUNTIME_PROCESS、2 EVIDENCE、3 STRUCTURAL）、
  8 投影字节比对 8/8、release 恒 RELEASE_BLOCKED；gate sweep 动态枚举变为 1 aggregate +
  37 specialized 全 PASS。Gate-36/37 因新 `exclusion.rs` 重新派生并归档 p46 投影世代，
  disposition 保持 CLOSED。
- 治理非声称：CMV-054/055/056 保持敌对同 UID、生产线性化权威、断电耐久性的阻断/未验证状态；
  MSRV 1.89、冻结计数（14 digest domains/22 journal events/11 runtime commands/ABI 775/
  SpecificationId 74/rules 531）、CPV/DLV 及更早诊断编号、31+ 历史 oracle 语料均未变化；
  无新 registry 依赖、无 `unsafe`、零 git 提交。

## 51. Evidence epoch publication closure（开发验收证据世代，阶段门 41）

章程原文编号为 P47 / Gate 39。仓库里 Gate 39 已是 `authority-boundary-evaluation`，
Gate 40 已是 `cross-uid-isolation-evaluation`。本段因此登记为下一道 specialized gate：
`spec-check evidence-epoch-publication-closure`。诊断前缀 `EEV-` 注册前全仓无冲突。
不改写 P45–P49 冻结字节。本段的 Evidence Generation 不是生产 Durable Execution Generation。

格式：`source → previous_gap → implementation → actual_test → evidence_level → remaining_blocker`

- P46 repair R1 分表 → 进程启动与断言仍可能被后续发布混用 → `launches[]` / `assertions[]` 保持分表，断言不能创建 launch → `assertion_cannot_mint_a_launch_and_publish_is_loadable` → LOCAL_PUBLICATION_OBSERVED → none-within-local-publication-scope
- P47-0 调度勘误 → 全局 `SPAWN_SEQ` 已在既有 harness 改为 per-case `BTreeMap`，但本会话未在并行 clippy 下重跑 P46 race suite → 源码断言 `p47_0_spawn_seq_is_per_case_in_existing_harness` → STRUCTURAL_VERIFIED → stressed P46 rerun not repeated this session
- 稳定 launch 身份 → 身份不得含全局调度序或 PID → `eev-launch:{case}:{role}:{seq}` → `logical_ids_ignore_other_cases_and_pids` 与 32 次真实 `Command::spawn` → PROCESS_EXECUTION_PROVENANCE_VERIFIED → none-within-local-publication-scope
- Evidence Generation → 仅 HEAD 不能代表脏工作树 → `GenerationSpec` 要求 64-hex source tree identity，且不得等于 revision → `eev_source_identity_required`；门禁重算输入清单 → LOCAL_EVIDENCE_GENERATION_VERIFIED → none-within-local-publication-scope
- Ledger/Sidecar 同世代 → 混世代可被拼成 PASS → `PublishedGeneration::load` 拒绝 sidecar/ledger generation 不一致；夹具 `EEV-025` → `staging_and_mixed_generation_fail_closed` → LOCAL_ARTIFACT_PUBLICATION_CONSISTENCY_VERIFIED → none-within-local-publication-scope
- 部分发布 → staging / 武装失败点不得可消费 → PF-15 `armed_failure_does_not_publish`；staging 夹具 `EEV-033` → LOCAL_ARTIFACT_PUBLICATION_CONSISTENCY_VERIFIED → directory fsync is not a power-loss proof
- 并发重跑 → 两个 generation id 不得互相覆盖 → `eev_concurrent_generations_are_isolated`；emit 内两线程各发布一个 id，两个 load 均成功 → LOCAL_CONCURRENT_REGENERATION_VERIFIED → not a Cargo target-dir race test
- 独立校验 → 第二套事实模型会漂移 → Python validator 独立重算摘要并拒绝 15 类负例；272-case oracle 的 expected 不从 actual 反推 → INDEPENDENT_EVIDENCE_VALIDATION_VERIFIED → full workspace regression not finished in this session
- 历史兼容 → 新发布不得改写冻结报告 → `historical-pins.json` 由门禁对 20 个既有文件重算，0 drift → HISTORICAL_ARTIFACT_INTEGRITY_VERIFIED → pins cover a declared set, not every historical byte
- 治理 → 本地 SHA-256 不是外部签名，同 UID 敌对替换与断电耐久性未验证 → `power_loss_durability_verified=false`，`hostile_same_uid_protection_verified=false`，`release_readiness=RELEASE_BLOCKED` → GOVERNANCE_NON_CLAIM → EEV-054/055/056 remain non-claims
