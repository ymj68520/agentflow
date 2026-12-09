# P8 阶段报告 — Effect / Resource / Delegation / Policy / Information Flow / Recovery Safety

> **文档编号**：AF-PHASE-P8-SECURITY-ENFORCEMENT@1
> **日期**：2026-11-04
> **入口**：P8 任务（Exact EffectIntent、八交集 EffectGrant、ResourceHandle、
> Delegation 衰减、PDP/Obligation、Provenance/Taint、Credential Broker、单一
> Adapter Dispatch Gate、ProviderDispatchRecord、EffectReceipt/UNKNOWN
> Reconciliation、Compensation、Effect Budget、P4–P8 E2E）
> **配套矩阵**：`docs/implementation/spec-coverage.md` §12
> **范围**：新 crate `crates/af-effect-runtime`（INTERNAL / NON-WIRE / NOT
> PRODUCTION PUBLISHED；FakeProvider/FakePolicyEvaluator/FakeCredentialBroker/
> FakeReconciler；显式 LogicalInstant；无外部 I/O、无真实凭据、无生产安全服务）。
> **核心交付**：`ActualEffects ⊆ GrantedEffects ⊆ DeclaredEffects` 由执行入口强制执行
> （拒绝路径 FakeProvider call count==0，94 项自动测试）。

## A. 环境与 Git + P7 基线统计差异解释（任务 §1.1）

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（本轮零提交） |
| P8 起点（可复现复核） | **110 文件 / 35 porcelain**（默认）或 **110 porcelain**（`--untracked-files=all`），聚合 md5（全文件内容）`ac808c1e…` |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1） |
| 主开发机 | fwq（cargo 1.91.1，显式 `$HOME/.cargo/bin` + `CARGO_HOME=…/cache/cargo-linux-primary-v1`） |

### A.1 P7 「35/110 vs 29/106」差异的可复现结论

任务要求建立统一统计方法。已固化脚本 `/tmp/p8_baseline_stats.py`（
`git status --porcelain=v1 -z --untracked-files=all`，NUL 解析，rename 取新路径，
按字节序排序，逐文件 md5，聚合行 `<path>:<md5>`）。两机同脚本同结果：

- **porcelain records**：默认模式 35（15 tracked-modified + 20 untracked 记录，其中
  untracked 目录折叠为一条）；`--untracked-files=all` 模式 110 条（每实际文件一条）。
- **实际文件数**：110（78 P7 前 untracked + 10 P7 前 tracked-modified + P7 新增
  crate 16 文件 + P7 报告 1 + clippy 卫生改写的 5 个干净 tracked 文件
  af-flow/af-contract×2/af-portable×2）。
- 「29 porcelain / 106 文件」是 P7 报告正文的算术错误（漏计 5 个 tracked-modified；
  16 crate 文件与 16 文件目录计数混淆）。P7 消息总结的 35/110 正确。
- **聚合 md5 不可跨脚本比较**：`ac808c1e…` 为「全部文件字节拼接」法；本轮脚本为
  「排序后 path:md5 行拼接」法（P7 结束值 `8dcf9530…`，两机一致）。差异仅为编码
  方式，内容无漂移（两种方法在两机上结果各自相同）。P8 结束统计：默认 37 porcelain / `--untracked-files=all` 142 records、**142 实际文件**、聚合 md5（path:md5 行法）以同脚本在两机上的实时计算值为准（自引用：该值包含报告自身，故不在报告内固化），阶段交付消息记录终值；P8 仅修改 Cargo.toml/Cargo.lock 两个 tracked 文件，新增 af-effect-runtime 31 文件 + 本报告，未触碰冻结制品。

## B. 规范核验与 30 对象机器字段审计（任务 §2.1）

独立全文提取 v6/SPEC/17 AFIDL/SHEETS 后逐项审计。**字段级 FROZEN 的只有静态声明侧**：
`EffectSignature`（`spec/idl/effect-signature.afidl`）、`ResourceTypeRef`+Requirement
Row（resource-requirement.afidl）、IR `ResourceSlot`（semantic-core）、flow
labels/summary/two-kind constraints（information-flow.afidl）、usage/recovery
signatures、13 字段 ComponentContract。

运行时安全平面全部 **NORMATIVE_SEMANTICS_ONLY / INTERNAL_MODEL / MISSING**：

- **MISSING**：`EffectIntentDigest`（无类型/domain，仅 P6 evidence.rs 有内部字符串占位）。
- **NORMATIVE only（无 AFIDL/Rust）**：EffectDeclaration（阶段名）、EffectIntent、
  EffectGrant、ResourceBinding、ResourceHandle、ResourceAdapter、Principal、
  DelegationGrant、RunAuthorityEnvelope、ScopeAuthority、PolicyDecision、
  RuntimeObligation、ObligationEvidence、CredentialLease、RecoveryCapsule、
  BudgetReservation、ValueEnvelope、ProvenanceRef（有 `"provenance"` hash domain 名
  但无 node schema）、SecurityLabel、TaintSummary、Declassification、Endorsement。
- **INTERNAL_MODEL（P4/P6 已有模拟）**：EffectReceipt（P6 `EffectReceiptModel` +
  P4 `EffectReceiptState` 四态）、CredentialRequirement（P6 envelope 字符串标签）、
  ProviderDispatchRecord（P6 内部 fake）、UsageReceipt（P6 label-only）。
- 事件/命令名冻结：`EffectReceiptRecorded/EffectReconciliationResolved`、
  `EvaluateRuntimeObligation/CancelRuntimeObligation`（af-spec registry）。

**规范缺口/口径（不静默补齐，报告记录）**：

1. 五词安全失败词 `DENIED/OBLIGATION_PENDING/REAUTH_REQUIRED/POLICY_UNAVAILABLE/
   PROTOCOL_VIOLATION` 是任务 §8.2 口径；v6 无逐字集合（最近锚点 §8.6/§24.20
   `UNAVAILABLE != DENIED`、§15.7 obligation 四态、§24.15 六 plane 异常分类）。
2. EffectIntentDigest 字节布局/domain 未冻结 → 本轮 internal_sha2 受限摘要 +
   typed 字段相等双校验，显式不宣称 ABI。
3. bounded-open effect row 的运行时上界规则、CommandSlotKey 取值（P7 同类缺口）、
   cross-epoch delegation 迁移、CONFLICTING_EVIDENCE 与 P4 reducer aggregate 接线、
   Audit/Incident plane 对象均缺失。

## C. 代码增量（crate DAG 无环）

`af-effect-runtime → af-core/af-spec/af-semantic/af-effect/af-resource/af-flow/
af-usage/af-ir/af-reference-interpreter/af-durability/af-worker-protocol`；
dev-deps：af-idl/af-interaction-runtime/serde_json。**不依赖 af-compiler**（P3 发布门
零引用，static 词法验证）。22 个 src 文件 + 8 个测试文件 + common。

| 文件 | 职责 |
|---|---|
| `identity.rs` | 8 类 P1 分类 ID：EffectIntentId/ProviderDispatchId/ReservationId/ObligationId/ReconciliationId(RuntimeOccurrence)；GrantId/CredentialLeaseId(AuthorityLease)；ProvenanceNodeId(ContentDigest) |
| `intent.rs` | ExactEffectIntent（v6 §22.10 全绑定）、ExactArgument、LogicalResourceIdentity、Subject、Purpose(Forward/Reconciliation/Compensation)、RecoveryContract、digest_hex（internal）、grant_still_covers（TOCTOU/generation） |
| `declared.rs` | DeclaredEnvelope（frozen EffectSignature 上界）、OccurrenceLedger、Unknown/Open 行不发 grant、guard InputEquals、bounds 计数 |
| `resource.rs` | ResourceBinding/ResourceHandle（8 绑定）/CapabilityCeiling/HandleState/attenuate（只减不增 + chain）/FakeResourceAdapter；9 类 ResourceDenial |
| `authority.rs` | Principal(5 kind，无 Agent/LLM)、AuthorityCeiling(subset/covers)、DelegationGrant(9 字段)、DelegationChain（effective_ceiling 链上验证）、RunAuthorityEnvelope、LiveSafetyOverlay（单调收窄 + sticky revoke）、10 类 AuthorityDenial |
| `policy.rs` | PolicyDecision 6 态、SecurityFailure 5 词、PolicyEvaluator trait、FakePolicyEvaluator（无注入=Denied）、RecordingPolicyEvaluator（强制 re-evaluate）、ObligationStore（4 态 + exact-digest/approver/one-time/expiry 证据） |
| `grant.rs` | `authorize()` 八交集顺序门（declared→delegation→scope→live→resource→infoflow→fence→PDP→obligation→budget）、EffectGrant（single_use/consume/fresh_copy/test_only seam）、ExecutionFence/InfoFlowEnforcer trait seam、facet-tagged GrantDenial、GrantEvaluation(Granted/Denied/ObligationRequired) |
| `credential.rs` | OpaqueToken（私有构造、redacted Display）、CredentialLease（audience/resource/op/attempt/intent/TTL/rotation）、FakeCredentialBroker（issue/rotate/revoke/verify 6 绑定） |
| `lineage.rs` | ProvenanceStore（content-addressed、acyclic、source/derive/model_output/task_output/privileged_transform）、11 LineageKind、ValueEnvelope、LineageClosure（transitive taint/label/min authority/unknown） |
| `infoflow.rs` | InfoFlowGate：actual_summary（DAG 遍历，transform 对 source 透明）、按 frozen sink classification 分流 Egress/Influence、复用 frozen `af_flow::canonical::check_flow`、TrustedTransforms 受权 declass/endorse 节点验证 |
| `dispatch.rs` | 单一执行入口 `dispatch()`（fence→grant digest/consume→handle→credential→stage/commit record→provider）、DispatchLog（staged≠committed）、DispatchCrash 4 点、5 类 DispatchRefusal |
| `provider.rs` | FakeProvider（key 计数/idempotent dedup/lose_response/stale generation/inject 4 reality） |
| `receipt.rs` | EffectReceipt（immutable）、ReceiptLedger（idempotent redelivery、ConflictingEvidence quarantine 无第五态、StaleGeneration/AttemptClosed late 保留）、applied_in_canonical_order、has_unresolved_unknown |
| `reconcile.rs` | FakeReconciler（purpose=Reconciliation 校验）、ReconciliationResolution（追加证据）、retry_decision（4 reality×keyed→4 decision） |
| `compensation.rs` | compensation_plan（仅 APPLIED、逆 canonical 序、UNKNOWN/PARTIAL 阻断、缺 contract 阻断、稳定 key）、purpose/recovery 标记 |
| `budget.rs` | SemanticBudget（有限 meter、Reserve→Settle；retry 同 digest 复用；UNKNOWN held；NOT_APPLIED release；PARTIAL actual；Forward/Recovery 分账）、UsageEvidence immutable |
| `crash.rs` | 18 CrashPoint + RecoveryCapsule + decide()（record-not-called 与 provider-called gap 分离）+ matrix() 逐行 committed/reality/allowed/forbidden/invariant |
| `invariants.rs` | EnforcementSnapshot/check_inclusion（事后重推导 Actual⊆Granted⊆Declared、single-use、UNKNOWN 未 reconcile） |
| `time.rs` | LogicalInstant（expiry 显式输入，无 wall clock） |

**未修改任何既有 crate**（P1–P7 成果与冻结制品零触碰；Cargo.toml/Cargo.lock 仅成员注册）。

## D. Effect / Resource（执行强制证据）

- **Contract 上界**：Unknown 行/越界 op/scope/guard 不满足/bounds 耗尽 → DeclarationDenial；
  `database.read<table=customer>` 与 `network.egress` 严格区分（mechanism capability
  不是 semantic effect，测试实证）。
- **TOCTOU**：改参数/改 resource scope/改 generation 均使 digest 改变，grant 与 lease
  双重拒绝（`grant_still_covers`、CredentialDenial::IntentRebound）。
- **Confused-deputy 全向量**：handle 跨 run/attempt、read ceiling 做 write、scope 不
  覆盖、identity 错配、revoked/expired、adapter 错配——8 例全部拒绝且 provider 零调用。
- **Attenuation**：child handle 只能取父 ceiling 子集并记录 chain；请求父没有的 op
  被拒。

## E. Delegation / Policy / Credential

- 衰减链：amplification/redelegation/cycle/depth/expiry/revoked/grantee/run/scope
  9 类拒绝；effective ceiling 为链上交集；scope ceiling 是独立 facet（endorsement
  通过 info-flow 但仍被 delegation facet 拒绝，chain C 实证「endorsement 不授权」）。
- Live safety：rev1 收窄（撤销 read）后拒绝；rev2 试图加回 read 被
  CeilingAmplification 拒绝（sticky revocation）。
- PDP：Deny 与 PolicyUnavailable 为不同拒绝分支；无注入默认 Denied；REQUIRE_* 打开
  ObligationRequired；RecordingPolicyEvaluator 证明 evidence 后重新评估（无缓存 ALLOW）；
  AllowWithConstraints 携带约束到 grant。
- Obligation：exact digest 绑定、approver 主体、one-time 证据不可复用、参数改变使旧
  approval 失效、approval 不突破 declared envelope。
- Credential：audience/resource/operation/attempt/intent digest/TTL 6 绑定；rotation
  保持绑定且 rotation=1，旧 lease 保持 revoked；opaque token 只显示 `<opaque>`。

## F. Information Flow

- 四维分离（Provenance/Trust/Taint/Flow），无 trust_score；source→derive→model
  output 全程保留 external_untrusted taint；model output 固定 ExternalData 指令权威
  + model_generated taint + influence_unknown；「sanitized/schema-valid 不 endorse」。
- 两类 flow 独立：plain sink（model.invoke）走 DataEgress（需 declassification），
  decision-capable sink（database.write）走 DecisionInfluence（需 endorsement）；
  frozen `check_flow` 的 UnknownExternal/influence_unknown→Unproven 路径由 DAG 遍历
  精确供源（transform 节点对 source category 透明，label 取 transform 节点自身集合）。
- Declassification：普通 component 可记录节点但 gate 拒绝；受权 contract +
  evidence_ref + label 实际移除才放行；lineage 新节点保留。Endorsement 同理但不授予
  EffectCapability（chain C 双重断言）。
- Provenance DAG：unknown parent 拒绝、环检测、content 冲突拒绝；closure 取最弱
  authority（min）。

## G. Adapter Gate / Receipt / Recovery

- **双门**：StartPermit(fence) 有效但 grant digest 不匹配 → 拒绝、零 record 零调用；
  grant single-use 消费后第二次 dispatch 拒绝。
- **Record before call**：stage 未 commit 的 crash 点 provider 计数 0、committed 0；
  committed 后 provider 已执行而 response lost → ResponseLost（record 存在、计数 1、
  无 receipt），恢复决策 reconcile/禁 blind retry。
- 稳定 idempotency key 两次 dispatch → provider 只执行一次（返回 idempotent-redelivery）。
- Receipt：同 dispatch 同 state 幂等；异 state 进 ConflictingEvidence quarantine（
  原 receipt 不动）；stale generation / attempt closed 进 late quarantine 不丢弃。
- **18 点 crash matrix**：每行 forbidden 含「blind retry」于 P6/P7/P12/P13；
  RecoveryCapsule 区分「record committed but provider not called」（可幂等 dispatch）
  与「provider called」（必须 reconcile）；worker lost 不允许 assume NOT_APPLIED。
- Reconciliation 是 purpose=Reconciliation 的受控 intent（forward intent 直接调
  reconciler 被 IntentNotReconciliation 拒绝）；STILL_UNKNOWN 保持 BlockedStillUnknown。

## H. Budget / Usage

Reserve 未知 meter fail-closed（不是零预算）；超限 WouldExceed；retry 同 digest 复用
held；UNKNOWN settle 保持 held（remaining 不恢复），reconcile 证明 NOT_APPLIED 后
release（恢复满额）；PARTIAL 按 actual 记账并出 UsageEvidence；Forward/Recovery 预算
独立；compensation 消耗 recovery 不退还 forward。

## I. P4–P8 E2E（任务 §16 四链，全部通过）

| 链 | 关键断言 |
|---|---|
| A 授权成功 | grant→lease→committed record→provider 恰好 1 次→APPLIED receipt（独立于 outcome）→budget settle→事后 `check_inclusion` 通过 |
| B 权限不足 | scope delegation 缺 write：GrantDenied::Authority；fence/handle 有效但「grant」digest 错配→Refused；provider total 0、record 0、预算不消耗 |
| C untrusted influence | signal taint→write：未注册 endorser 时 gate 拒绝；受权 endorsement 后 infoflow 通过但 delegation facet 仍拒绝（不放大权限） |
| D UNKNOWN/reconcile | lose_response→ResponseLost（执行 1 次）→capsule 禁 blind retry→STILL_UNKNOWN receipt 阻断+budget held→受控 reconciliation 证明 NOT_APPLIED→SafeAfterNotApplied+预算释放 |

## J. Test Gate（locked/offline/单 Job，RUST_TEST_THREADS=2）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | **FMT_EXIT=0** | **0** |
| spec-check | 17 AFIDL / 0 cross-reference errors | 同 |
| `cargo clippy --all-targets --all-features -- -D warnings` | **0**（全 workspace） | **0**（全 workspace） |
| `cargo test --workspace -j 1` | **135 result lines / 842 passed / 0 failed / 0 ignored**（日志 `/tmp/p8-full-test-local.log`） | **135 / 842 / 0 / 0**（日志 `/tmp/p8-full-test-fwq.log`，`TEST_EXIT=0`） |

- P8 crate：**94/94**（intent 10、authority/resource 16、policy/obligation 9、
  infoflow 11、adapter 10、receipt/recovery 11、compensation/budget 12、e2e 4、
  static 10，含 lib 单测 1）。
- P1–P7 全回归：P7 基线 124 result lines/748 tests → P8 135/842（+11 结果行、
  **+94 测试，全部来自 af-effect-runtime**）；P1–P7 crate 零回归。两机总数一致。
- **guardian/cgroup 未实际执行**：`tools/run-thesis-gate.py` 适配层两机仍缺失（P5 起
  记录偏差）；上表为受限环境白名单 cargo 验证，**不宣称为受监管正式 Gate**。无
  sleep/thread/wall clock/真实网络，确定性交错（LogicalInstant、显式注入、CAS/门顺序）。

## K. 架构不变量

1. **Actual⊆Granted⊆Declared**：grant 门事前强制 + `check_inclusion` 事后重推导；
   所有拒绝路径 provider 计数为 0（8 个测试二进制多处断言）。
2. **无新 Workflow Truth Plane**：本 crate 不碰 P5 journal/admit/commit；grant/lease
   = Security Authority，dispatch/receipt = External Reality Evidence，budget/usage
   = Accounting，provenance = Data Lineage（v6 §25.6 归属）；无万能 security_context。
3. **冻结词汇零变更**：22/11/5/13 全经 af-spec/af-* 消费；无 escape literal；无新
   digest domain（仅 internal_sha2）；运行时安全类型无 serde derive（static 词法）。
4. **PolicyDecision ≠ EffectGrant ≠ EffectReceipt ≠ TaskOutcome**：四对象类型/平面
   分离；ALLOW 不产生 receipt；receipt 不推进 lifecycle。
5. **StartPermit 必要非充分**；grant 不可跨 intent（digest 绑定 + single-use）。
6. **Raw credential 不入 workflow value**（OpaqueToken 私有构造）；untrusted content
   不自我提升指令权威；UNKNOWN 不盲重试；compensation 不改 forward history、不退款。
7. P3 publishable/af-compiler 零引用；P2 draft_blocked、Analysis8 staging、frozen
   registry/golden 未触碰。

## L. 风险与阻断

- 全部运行时安全对象 field-level AFIDL 未冻结（SCHEMA_FROZEN=0）；
  EffectIntentDigest 无正式 domain/字节布局。
- Dispatch-record-before-call 仅进程内事务（DURABLE_VERIFIED=0；P5 真实后端缺失）；
  broker/provider/reconciler/policy 均内存 Fake（PRODUCTION_VERIFIED=0）。
- Production Reducer、正式 Writer/Attempt/Grant Authority、真实 Artifact/Value/
  Receipt/Secret Store、Audit/Incident plane、Provider 真实 idempotency 对账协议缺失。
- ExecutionFence/InfoFlowEnforcer/PolicyEvaluator 为 trait seam，生产接线（P6
  StartPermit 真实验证器、frozen flow execution relation catalog 注入）待后续阶段。
- P3 publishable blockers、P2/P4 missing_machine_fields、TODO-RETRIEVE-001..004、
  guardian/cgroup 缺失维持原样。

## M. 下一阶段输入（区分冻结契约/内部模型/BLOCKED）

可复用内部接口（全部 NON-WIRE）：`authorize(AuthorizationInputs)` 八交集门；
`ExactEffectIntent/digest_hex/grant_still_covers`；`dispatch(DispatchInputs)` 单一入口；
`DelegationChain/LiveSafetyOverlay`；`FakePolicyEvaluator/ObligationStore`；
`ProvenanceStore/InfoFlowGate/TrustedTransforms`；`FakeCredentialBroker`；
`SemanticBudget(reserve/settle)`；`ReceiptLedger/FakeReconciler/retry_decision`；
`compensation_plan`；`crash_matrix/RecoveryCapsule`；`check_inclusion`。
冻结可直接依赖：af-effect 声明代数、af-flow check_flow/catalog、af-usage signatures、
af-contract 13 字段契约、P5 gate/outbox/fencing、P6 barrier/evidence。
BLOCKED：上述全部 field-level AFIDL、真实存储/服务、Audit/Incident 对象、bounded-open
运行时行、CONFLICTING_EVIDENCE↔P4 aggregate 接线。本阶段未开始下一阶段。
