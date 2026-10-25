# Agent 可组合工作流平台 — 架构 SPEC（会话决议整合版）

> **文档编号**：AF-ARCH-SPEC-2026-10-25  
> **状态**：Working Consolidation / 待逐条原文校对  
> **形成日期**：2026-10-25  
> **范围**：仅软件架构、规范、接口、状态机、持久化、开发验证；不含市场、商业、排期等非开发议题。  
> **本版依据**：项目内四条指定会话的可见上下文/决议摘要，以及本项目已提供的 v1 规范冻结文档。**不是对四条会话完整逐字记录的校验版本**。

## 0. 文档约定、证据界限与优先级

### 0.1 指定会话

按会话演进顺序纳入：

1. `实现第一版`（2026-10-20 起）
2. `分支 · 实现第一版`（2026-10-22 起）
3. `分支 · 分支 · 实现第一版`（2026-10-22 起）
4. `分支 · 分支 · 分支 · 实现第一版`（延续至 2026-10-24）

### 0.2 结论等级

- **CONFIRMED-BASELINE**：已在提供的 v1 规范冻结文档中明确成型的语义约束。
- **CONFIRMED-ROUND**：在可见会话摘要中可证明用户已经确认某轮的编号范围；该标签**不意味着已取得该轮每条规则全文**。
- **DERIVED**：为整合既有基线而做的架构归纳，不冒充用户对每一条新文字逐项确认。
- **TODO-RETRIEVE**：决议范围已知，但缺少四条会话的完整回答正文，因此须补录精确定义。
- **TODO-DESIGN**：仍未讨论、未决定或尚无证据证明已经冻结的领域。
- **TODO-ARTIFACT**：语义已形成，机器可读规范或实物测试尚未落地。

**重要**：后续对话里“确认 XX1–XX20”说明该轮获得确认，但只凭摘要不能逆向重建 XX1 至 XX20 的具体内容。本文绝不伪造这些条目的文字，也不将“已同意讨论主题”等同于“该主题所有具体接口已冻结”。

### 0.3 规范性关键词与冲突处理

`MUST`、`MUST NOT`、`SHOULD`、`MAY` 分别表示强制、禁止、建议、可选。此文对 v1 规范冻结材料的忠实摘编标作 **BASELINE**；对尚未确认的后续开发解释标作 **DERIVED**。若未来获得四条会话完整原文：以**较晚的、明确确认的同一议题决议**覆盖较早方案；必须记录 supersedes 链，不可静默删除历史决议。不存在原文的条目不能升级为逐条规范性决定。

## 1. 核心目标与系统边界

### 1.1 目标

打造用户能够通过拖拽、DSL、SDK、API 组合 Agent、工具、决策、等待和控制结构的可编排平台。业务级 Agent 不作为内核原语，运行时须支持确定性工作流与可界定的 Agent Loop。UI 不是执行语义的真相源，所有入口最终落到同一个 Canonical Semantic IR。

### 1.2 非目标

v1 不承诺对任意第三方外部 Effect 的 exactly-once；不提供隐式回滚、通用可变 workflow state、随意修改运行中的 Executable Plan、任意控制图原地演进，亦不以模型输出替代授权审查。

### 1.3 架构总览（BASELINE）

```mermaid
flowchart TB
  Studio[Studio / CLI / SDK / AI Builder] --> Compiler[Semantic Compiler]
  Compiler --> IR[Canonical Semantic IR]
  IR --> Plan[Immutable Executable Plan]
  Plan --> Owner[Run Owner / Pure Reducer]
  Journal[(Canonical Journal)] <--> Owner
  Owner --> Outbox[Durable Command Outbox]
  Outbox --> Sched[Scheduler / Dispatcher]
  Sched --> Worker[Task Attempt Workers]
  Worker --> Candidate[External Semantic Candidate]
  Candidate --> Owner
  Worker --> Gateway[Resource / Effect Adapters]
  Gateway --> External[Models / Tools / MCP / A2A / APIs]
  Policy[Delegation / Policy / Grants] -.enforce.-> Owner
  Policy -.enforce.-> Gateway
  State[(Checkpoint / Artifact / Provenance)] -.projection.-> Owner
```

Canonical Journal 与 Pure Reducer 负责语义真相；Queue、Scheduler、Worker、Checkpoint、Trace 等是物理实现或投影，不得以其状态覆盖 Canonical Journal。

## 2. Semantic Kernel（BASELINE）

### 2.1 原语

内核的五个语义对象为 `Value + Task + Await + Control + Resource`。其中 `Value` 为不可变数据；`Task` 为有限可调度执行；`Await` 为不占 Worker 的持久等待；`Control` 为结构化生命周期组合；`Resource` 为需显式绑定与授权的状态能力。Effect、Identity、Budget、Information Flow 等是横切合同，而非额外原语。

### 2.2 统一合同

```text
Computation<I, O, FailureRow Φ, EffectRow ε, ResourceRow R>
  + InformationFlow F
  + Usage U
  + Recovery K
  + ExecutionRequirements X
```

组合必须保持合同闭包。Agent 是复合库与受限 Loop，不允许开启独立持久化与权限体系。

### 2.3 结构化控制与表达式

Semantic IR = Structured Control Tree + Scoped Typed Dataflow Graph + Contract Tables。控制所有权与数据依赖必须分开；跨 Scope 的 Value 经过明确出口/合并。Expression 只能为 pure、bounded、deterministic、versioned、side-effect-free。13 个 v1 Opcode 固定：

```text
INVOKE@1, AWAIT@1, SEQUENCE@1, SELECT@1, PARALLEL@1,
RACE@1, ITERATE@1, RETRY@1, TIMEOUT@1, HANDLE@1,
SCOPE@1, COMPENSATION_SCOPE@1, CALL_SUBFLOW@1
```

### 2.4 Agent、Instance 与 Session

Agent Definition 只是复合定义，不自动构成 Principal；Agent Instance/Scope 为一次实际执行语境，需要拥有独立作用域、状态引用、权限衰减与追踪身份。AgentSession 与 AgentInstance 的基数、复用、并发一致性曾在指定会话中被明确设为专轮议题，但**无法从当前摘要取回最终 J/K 类逐条规则文本**，须以 `TODO-RETRIEVE-AGENT-01` 补录，避免误设为 1:1。

## 3. Workflow Runtime 语义（BASELINE）

### 3.1 分层身份

```text
WorkflowDefinition -> PublishedWorkflowVersion -> ExecutablePlan
WorkflowRun -> ExecutionEpoch -> ScopeInstance
ScopeInstance -> TaskInvocation -> TaskAttempt(s)
WorkerLease / DispatchFence != Workflow ownership
```

同一逻辑 Invocation 的 Retry 产生新的 Attempt；不同 loop iteration 产生新的 Invocation。Worker 只执行 Attempt，不拥有 Run。

### 3.2 状态与事件

Run 的语义状态为 `materialize(Plan, Baseline, Journal)`。每个 Run 具有单一 fenced canonical writer 与连续的 `journal_seq`；EventKey 用于判断 duplicate/conflict，不得 last-write-wins。RunStarted 是 seq 1；外部系统只提交 Candidate，必须经过 Canonical Acceptance Gate。

### 3.3 Journal、Reducer、Command

`Journal` 记录影响未来执行的 canonical facts；`Reducer` 以版本锁定语义对输入求值；`RuntimeCommand` 是可重发的执行意图，不等于事实。一次 AppendTurn 原子化提交 semantic decisions、state pointer、processed journal sequence、outbox。Checkpoint 是加速缓存，删除它也必须能仅从 Journal 重建状态。

### 3.4 故障恢复与副作用

任何 effect-capable Task 在 `TaskAttemptStarted` canonical barrier 之前 **MUST NOT** 执行 Effect。实际 Effect ⊆ Grant ⊆ Declaration。外部执行结果出现 UNKNOWN/PARTIAL 时，不得盲目重试；通过 provider reconcile、幂等证明或人工恢复形成可追踪决议。Cancellation 为协作式，cancel request 不能直接等同已撤销外部副作用。

### 3.5 Await、Signal、Timer、Child

长期等待通过 Await/Signal/Timer 表示，不占 Worker。Ingress 验证、规范化、持久化接收后才 ACK；early-signal race 必须由 durable mailbox 消解。Child lifecycle 归属 Scope；普通 Scope 不允许暗中 detached child。

### 3.6 Replay 与 Migration

Historical Replay、Recovery Replay、Fork/Counterfactual Run 是三种不同机制。RunManifest 锁定运行基线；语义迁移仅能经安全点产生新的 ExecutionEpoch，并留下 `MigrationApplied`。Existing Run 不可跟随 mutable Deployment 的 latest pointer。

## 4. 安全与授权边界（BASELINE）

Identity、Authority、Credential 互不等价。显式：Principal/Subject/Actor/Executor、DelegationGrant、RunAuthorityEnvelope、Scope attenuation、PolicyDecision、EffectGrant、ResourceHandle、CredentialBroker。子级权力只能收窄。外部内容不可自动晋升为系统级指令；raw credential 不得成为普通 Workflow Value。安全审计与数据溯源不得反向决定 Workflow 状态。

## 5. 组件、资源、协议与发布（BASELINE / DERIVED）

Component Definition/Contract 与 physical Implementation Digest 分离。资源通过 Type、Binding、Handle 三层表述；Artifact 不可变并具 digest、schema、provenance、classification；Memory 与 Workspace 是 Resource，不是 Kernel primitive。Tool、remote Agent、Worker 分别使用对应适配边界，MCP/A2A 不替代内部执行协议。发布产物包括 Canonical IR、Plan、Lock/Dependency、RunManifest/epoch baseline、规范标识与 Conformance vectors。具体包结构和接口字段以 AFIDL 制品化为准（尚需物化）。

## 6. 调度、存储、可观测性、开发者投影

- Scheduler 决定 placement/lease，不能自主确认任务成功或新 Workflow Decision；所有 effectful work 受 Started Barrier 与 fencing 约束。
- Durable Journal 是 workflow truth；Checkpoint 可重建；Artifact / Memory / Resource Mutation / Audit / Trace 各有独立所有权，不得混成万能 StateStore。
- Visual Studio、DSL、CLI、SDK、AI Builder 是同一 Canonical IR 的投影，不能绕过 Compiler、Run Admission 和 Authority Plane。
- Run/Scope/Invocation/Attempt/Agent Turn 需要可观察关联；Token 流、worker 心跳、Trace/日志一般不是 Journal 事实。

## 7. 四条会话的决议轨迹与溯源矩阵

下面只记录**可见的确认范围与轮次先后**，不为无法访问的完整助手回复杜撰条款。每一轮决议进入规范正文之前，必须附 `source_chat / round_id / exact_rule_text / supersedes / validation`。

| 顺序 | 会话轨迹 | 可见已确认内容/编号 | 完整规则级核对 |
|---|---|---|---|
| 1 | 实现第一版 | 六项初始确认；H1–H7；I1–I9；J1–J12；K1–K14；L1–L15；M1–M16；N1–N18；O1–O14；P1–P16；Q1–Q18；PA1–PA20；SB1–SB20；RA1–RA20；RG1–RG20；LC1–LC20；OC1–OC20；VF1–VF20 | TODO-RETRIEVE |
| 2 | 分支 · 实现第一版 | 承接至 TA1–TA20、PD1–PD20、ER1–ER20、AH1–AH20、EV1–EV20、SC1–SC20、PK1–PK20、PL1–PL20、PC1–PC20、RI1–RI20、WD1–WD20、SX1–SX20、CB1–CB20、VS1–VS20、ST1–ST20、QP1–QP20、DB1–DB20、SG1–SG20、CD1–CD20 | TODO-RETRIEVE |
| 3 | 分支 · 分支 · 实现第一版 | 可见继续确认 HT1–HT20、MW1–MW20、HG1–HG20、CE1–CE20、FE1–FE20、UA1–UA20、AE1–AE20、ES1–ES20、PV1–PV20 | TODO-RETRIEVE |
| 4 | 分支 · 分支 · 分支 · 实现第一版 | 可见继续确认 GC1–GC20、JC1–JC20、LM1–LM20、RU1–RU20 | TODO-RETRIEVE |

**限制**：项目摘要跨会话有承接重叠；上表不是关于各条讨论第一次出现在哪个精确聊天中的独立审计证明。编号为本项目会话约定的用户确认范围，而非本 SPEC 自行定义的 Rule ID。

### 7.1 可见的讨论锚点

- I：执行身份基础规范；随后讨论 AgentInstance / AgentSession 基数、状态所有权、并发一致性。
- J：进入 Workflow Runtime 的身份/状态机设计；K 之后进入 Journal、Snapshot、归档与投影。
- SC 后，用户明确要求只讨论开发，不讨论开发之外的内容。
- 其余两字母轮次：只确认已进行并获整轮批准；精确章节主题和技术参数须靠完整会话原文恢复。

## 8. 尚未完成事项：TODO Register

本节区分**未取得文本**与**未完成讨论/落地**。它们不自动意味着架构要重新设计。

| ID | 类别 | 状态 | 需要取得/完成的内容 | 完成证据 |
|---|---|---|---|---|
| TODO-RETRIEVE-001 | 会话文本 | TODO-RETRIEVE | 导出四条会话完整逐条 assistant 决议 + 用户确认 | conversation export、逐轮校验表 |
| TODO-RETRIEVE-002 | 决议追踪 | TODO-RETRIEVE | 为所有已确认范围逐条补齐 rule wording / supersedes / module | 机器可搜索 rule index |
| TODO-RETRIEVE-003 | Agent | TODO-RETRIEVE | AgentInstance/Session 基数、所有权、并发规则原文 | 经用户确认的 J/I 规则文本 |
| TODO-RETRIEVE-004 | 开发专题 | TODO-RETRIEVE | PA 至 RU 各轮章节标题、前提、20 条条款全文及前后冲突消解 | 来源映射和差异审计 |
| TODO-ARTIFACT-001 | AFIDL | TODO-ARTIFACT | 全部规范 IDL/registry/table/golden corpus 实际文件 | 机器校验通过 |
| TODO-ARTIFACT-002 | Canonical | TODO-ARTIFACT | ACE1 编码、digest/identity 向量，独立实现一致 | golden vectors + 双实现 |
| TODO-ARTIFACT-003 | Reducer | TODO-ARTIFACT | Pure Reference Interpreter，Journal→State Digest Oracle | 可重放一致性验证 |
| TODO-ARTIFACT-004 | Opcode | TODO-ARTIFACT | 13 Opcode normative sheet 转为可执行 conformance | 全 opcode vectors |
| TODO-ARTIFACT-005 | Failure | TODO-ARTIFACT | Crash-gap、UNKNOWN、fencing、ownership、checkpoint、security negative vectors | 故障注入测试 |
| TODO-ARTIFACT-006 | Release | TODO-ARTIFACT | Spec Release Manifest、Compatibility Manifest、Upcaster Registry | 完整发布制品 |
| TODO-DESIGN-001 | 未讨论议题 | OPEN | 对四条会话全文核对后列出真正尚未讨论的开发议题；未核对前不得宣称“全部讨论完毕” | gap assessment |
| TODO-DESIGN-002 | vNext | DEFERRED | Multiwriter/CRDT、Detached child、Started live migration、dynamic Plan mutation 等 | 独立 vNext ADR（若启动） |

### 8.1 待办关闭规则

任何 TODO 不应因为“后续继续讨论”而自动完成；需取得明确决议原文、实施制品或可复现实验。TODO-RETRIEVE 的完成不等于 TODO-ARTIFACT 的完成。vNext deferred 不是 v1 发布阻断项。

## 9. Release Gate 与实现准备度

保留上一版冻结规范关于 mandatory profiles、optional profiles、deferred matrix 与 release-candidate blocking conditions 的正式口径，附录 A 逐字引入，避免本次会话整合中遗漏强制边界。**Architecture FROZEN ≠ Normative Artifacts MATERIALIZED ≠ Production Runtime VALIDATED**。

## 10. 文档维护流程

每条补录规范都需统一元数据：`rule_id`、`source_chat`、`round`、`status`、`normative_text`、`rationale`、`affected_modules`、`supersedes`、`conformance_vector`、`updated_at`。禁止用聊天摘要反向编造具体 Rule ID。采用本文件为整合入口，AFIDL/Opcode/Conformance 的机器可读文件作为实际规范权威，研究报告仅提供历史背景。后续变更须产出差异和兼容性分析。

---

# 附录 A. 已提供 v1 冻结规范的 Final Freeze Matrix（原文留存）

以下摘自项目所提供的 `agent-workflow-architecture-research-v6.md`，保留其原文字句，便于检查一致性；它不是对最新四个对话完整文本的替代。

## 二十五、v1 Final Normative Freeze Matrix / Implementation Readiness Boundary

这一章是v1的最终边界声明。它不增加任何新机制，而是确定：哪些内容已经可以被实现团队稳定依赖，哪些属于Optional Profile，哪些明确推迟到vNext，以及进入Release Candidate之前还必须物化哪些机器制品。

### 25.1 最终冻结判断

当前可以正式标记为：

```text
Architecture Discovery          CLOSED
Core Architecture               FROZEN
Semantic Model                  FROZEN
Durable Runtime Semantics       FROZEN
Security / Recovery Semantics   FROZEN
Distributed Authority Model     FROZEN
Public Projection Boundary      FROZEN

Normative Source Materialization    READY TO PRODUCE
Reference Oracle                   SPECIFIED / IMPLEMENTATION REQUIRED
Conformance Corpus                 SPECIFIED / FULL MATERIALIZATION REQUIRED
```

当前没有发现需要重新增加Core primitive或新增Authority Plane才能解决的cross-module contradiction。

### 25.2 v1 Mandatory Surface

`runtime-core@1` 的最低闭包包括：ACE1/AFIDL、Canonical IR、Executable Plan、Run Admission/RunManifest/ExecutionEpoch、Canonical Journal、Pure Reducer、SemanticExecutionState、13 Opcode、Runtime Command、Task Attempt/Started Barrier、Signal/Await/Timer/Child、Structured Concurrency、Cancellation/Timeout、Effect Intent/Grant/Receipt、UNKNOWN/Reconciliation、Value/Artifact/Provenance、Failure/Recovery separation、Identity/Delegation/Policy/InfoFlow以及Deterministic Replay。

`durable-runtime@1` 在此基础上还必须支持 Durable Journal、atomic AppendTurn、Command Outbox、Handler durable acceptance、PendingSemanticFact、Crash Recovery、Checkpoint replay equivalence、Effect crash-gap处理、Command idempotency与cancel tombstone。

`distributed-runtime@1` 再增加 Scheduler/Placement、AttemptLease fencing、AttemptExecutionGeneration、CommandDispatchFence、RunOwnershipLease、RunOwnerGeneration、JournalWriterFence、cross-region durable candidate ingress与owner failover recovery。

`secure-runtime@1` 必须完整实现 Principal/Subject/Delegation、RunAuthorityEnvelope、Scope attenuation、Policy/ProtectedIntent/Obligation、ResourceHandle、EffectGrant、Credential Broker boundary、InfoFlow与Security Audit；不能把简单RBAC包装成Secure Runtime兼容。

### 25.3 v1 Optional Surface

以下能力可以作为Optional Profile，不要求每个Core实现都具备，但一旦声明支持就不能自行改变语义：Distributed Scheduler、Multi-region Ownership、Secure Runtime、Audit Compliance、Advanced Effect Recovery、具体Worker transport、MCP/A2A adapter、语言SDK、Debugger/Public Projection、External Audit Anchoring等。

“Optional”表示**可以不实现**，不是“实现方式随意”。具体Provider、数据库、消息系统、UI框架、调度算法和Authoring语言仍属于实现/生态自由，只要满足相应Conformance。

### 25.4 v1 Explicit Deferred Matrix

以下能力明确不属于v1：

| 能力 | v1结论 |
| --- | --- |
| Per-Run active-active canonical multiwriter | `DEFERRED_VNEXT` |
| CRDT Journal merge | `DEFERRED_VNEXT` |
| Detached structured-concurrency child | `DEFERRED_VNEXT` |
| Started Task live migration | `DEFERRED_VNEXT` |
| Process/VM snapshot作为Workflow recovery truth | `DEFERRED_VNEXT` |
| Checkpoint作为canonical authority | `DEFERRED_VNEXT` |
| Destructive semantic Journal squashing / new genesis | `DEFERRED_VNEXT` |
| Dynamic Executable Plan graph mutation | `DEFERRED_VNEXT` |
| Runtime `latest` package/registry semantic resolution | `DEFERRED_VNEXT` |
| Marketplace动态新增Kernel Opcode | `DEFERRED_VNEXT` semantic extension mechanism |
| 通用exactly-once provider side effect保证 | v1不承诺 |
| 隐式业务transaction rollback | v1不承诺 |
| Generic mutable workflow StateStore | v1明确禁止，未来也需重新论证 |
| Raw Credential作为Workflow Value | 明确禁止 |
| Generic `Any` semantic escape hatch | 明确禁止 |
| Debugger任意force-edit运行状态 | 明确禁止 |

### 25.5 实现团队现在可以稳定依赖的事实

```text
Kernel primitive set will not expand inside v1.
The 13 runtime opcodes are the complete v1 control kernel.
Runtime Command set remains 11 in v1.
Journal → Reducer is the only SemanticExecutionState mutation path.
Task effect-capable code starts only after the canonical Started Barrier.
External effects go through Effect Intent / Grant / Resource Adapter / Receipt.
UNKNOWN remains first-class and blocks unsafe retry until recovery closes.
Run baseline is immutable except explicit Migration to a new ExecutionEpoch.
Per-Run canonical writer is a single fenced writer.
Checkpoint never becomes semantic authority.
Audit never becomes Workflow semantic input.
Public/SDK/Visual convenience APIs cannot create new semantic mutations.
```

实现团队可以自由选择语言、数据库、physical journal layout、queue、scheduler实现、service/process topology、region topology、cache、checkpoint frequency、worker pool、transport encoding和observability backend；但不能自由改变 Journal ordering、Reducer transition、Opcode semantics、Command/Event identity、Started Barrier、UNKNOWN handling、Cancellation/Recovery、Authority attenuation、Run baseline pinning和writer fencing。

### 25.6 Authority Plane最终归类

任何新增correctness-critical状态都必须能归类到已定义Authority Plane：

```text
Canonical Workflow Truth
    → RunManifest / Plan / Journal / Reducer semantics

Security Authority
    → Delegation / Policy / Grant / ResourceHandle

External Reality Evidence
    → EffectIntent / ProviderDispatch / EffectReceipt

Coordination Authority
    → RunOwnership / AttemptLease / CommandDispatchFence

Accounting Authority
    → Budget / Usage ledgers

Security History
    → Audit

Data Lineage
    → Provenance
```

如果新数据库表声称“Runtime correctness依赖它”却无法归类，默认应视为可能正在创造未经规范的新Truth，必须先走架构审查。

### 25.7 Final Cross-module Consistency Check

最终一致性检查均已闭合：

```text
Journal vs State
    SemanticExecutionState = materialize(Plan, Baseline, Journal)

State vs Command
    only Reducer transition emits RuntimeCommand

Command vs External Fact
    ACK never changes Semantic State; results return as Candidate→Journal

Worker vs Effect
    no effect-capable code before canonical TaskAttemptStarted

Effect vs Retry
    UNKNOWN/PARTIAL unresolved => no unsafe forward retry

Run Baseline vs Deployment
    existing Run never follows mutable Deployment pointer

Ownership vs Semantics
    owner failover changes RunOwnerGeneration only, not ExecutionEpoch semantics

Checkpoint vs Journal
    checkpoint accelerates replay, never replaces canonical history

Audit vs Workflow
    Audit cannot drive Reducer or replace Primary Security Evidence

SDK/Visual vs Kernel
    every mutation maps to an existing normative Core operation

Agent vs Kernel
    Agent is a Composite; no Agent-specific runtime opcode required
```

### 25.8 Release Candidate Blocking Conditions

进入真正的v1 Release Candidate之前，以下项应视为blocking：

```text
All normative AFIDL sources materialized
All closed semantic tables materialized
All Specification IDs / Rule IDs allocated
No duplicate field_no / case_no
No unresolved cross-reference
ACE1 golden corpus frozen
Core digest / semantic-ID golden corpus frozen
Journal / Reducer / StateDigest golden corpus frozen
13 Opcode corpus frozen
Runtime Command / cancel-tombstone corpus frozen
Effect crash-gap / UNKNOWN / recovery vectors frozen
Ownership fencing vectors frozen
Checkpoint replay-equivalence vectors frozen
Security negative / Audit integrity corpus frozen
SpecificationReleaseManifest generated
CompatibilityManifest / Upcaster Registry generated
Independent Reference Interpreter passes Core corpus
At least two independent ACE1 implementations agree
No unresolved normative inconsistency
```

Mandatory Exact项失败即阻断相应Core/RC。Scheduler fairness等Invariant失败只阻断声明相关Distributed Profile的发布；Agent统计评测不参与Kernel语义合格判定。

### 25.9 最终项目状态

因此现在最准确的项目描述不是“架构仍在设计”，而是：

```text
Architecture                       FROZEN
v1 Semantic Specification          FROZEN
Normative Source Materialization   READY
Reference Interpreter              SPECIFIED / NOT YET IMPLEMENTED
Conformance Corpus                 SPECIFIED / NOT YET FULLY MATERIALIZED
Production Runtime                 OUTSIDE CURRENT SPECIFICATION WORK
```

从这个节点以后，核心工作的性质已经改变：不是继续寻找新的Agent框架抽象，而是把现有规范变成真正可编译、可测试、可发布、可由第三方独立实现的协议制品。

---


---

# 附录 B. 输入材料清单

- `agent-workflow-architecture-research-v6.md`（v1 规范冻结与 Final Freeze Matrix）
- `agent-workflow-architecture-research-v4.md`、`v3.md`（早期架构演进）
- `deep-research-report.md` 及 updated 各版（调研与历史语义）
- 目标四条会话的当前项目摘要（只可证明部分逐轮确认；并非全文）

**最终校对警告**：若四条完整对话包含超出 v1 基线的新的规范、替换或否决，须在取得原文后补录至正文，不得以附录 A 的较早冻结声明压过后续明确批准的决议。
