# Runtime Spec Registration / Staging / Compatibility Impact — P10

> **文档编号**：AF-RUNTIME-REG-IMPACT-P10@1
> **日期**：2026-11-05
> **性质**：**仅分析（analysis-only）**。本文件不执行任何重物化、注册或 golden
> 再生成；所有动作项均为待授权草案。P10 未修改 `spec/registry/**`、
> `spec/tables/rule-areas.json`、Analysis8 staging 与 portable golden（git
> 基线与两机哈希已证明）。
> **关联**：[runtime-machine-closure-register.md](./runtime-machine-closure-register.md)、
> P2 报告冲突 C-4、v6 §24.23 / §25.8。

## 1. 现状基线（机器核验，非估算）

| 制品 | 当前值 | 来源 |
|---|---|---|
| 已注册 SpecificationId | 74（全部 frozen；schema/schema_language/closed_table/digest/registry/encoding） | `spec/registry/specifications.json` |
| 已注册 RuleId | 531（全 must；14 area） | `spec/registry/rules.json` |
| rule areas | 14 个，**无 OPCODE** | `spec/tables/rule-areas.json` |
| ABI assignments | 775 active（0 retired/reserved） | `spec/registry/abi-numbers.json` |
| HashV1 domains | 14（含 `journal-event-payload`/`runtime-command-payload`/`semantic-execution-state`/`plan-core`/`run-manifest`/`lock-graph` 已登记） | `spec/tables/hash-domains.json` |
| AFIDL 模块 | 17（无 runtime journal/turn/outbox/state/worker 家族） | `spec/idl/**` |
| opcode runtime golden | 13/13 `draft_blocked`（TODO-ARTIFACT-003） | `spec/conformance/opcode/runtime-golden.json` |
| Analysis8 staging | 8 个 `g01-*-staging` 快照，内含 `analysis8-rules.json`/`analysis8-specifications.json` 固定摘要 | `spec/conformance/g01-*` |
| P10 runtime 合同 | 52（FROZEN_MACHINE_DEFINED = 0） | closure register |

## 2. 待正式注册的 SpecificationId（按合同族归并）

下列家族在当前 74 个 SpecificationId 中**均不存在**；任何注册都需要独立授权，
且 P10 的 `RUNTIME_WIRE_PREFIXES` 守卫会在未经授权的注册出现时立即 RCV-014。

| 拟议家族（草案名，非正式申请） | 覆盖合同 | 现状依赖 |
|---|---|---|
| `agentflow.runtime.plan@1` | M1-PLAN-CORE, M1-PLAN-LOCKGRAPH, M1-BINDING-SNAPSHOT | 已消费 `plan-core`/`lock-graph` domain；payload 编码仍是实现 DRAFT |
| `agentflow.runtime.run-admission@1` | M1-WORKFLOW-VERSION, M1-RUN-MANIFEST, M1-EPOCH-MANIFEST, M1-SEMANTICS-PROFILE, M1-RUN-ADMISSION | `run-manifest` domain 已登记未消费 |
| `agentflow.runtime.journal@1` | M2 全部 10 项 | `journal-event-payload` domain 已登记未消费；14 字段 envelope 与 22 payload 待字段化 |
| `agentflow.runtime.state@1` | M3 全部 12 项 | `semantic-execution-state` domain 已登记未消费；内部 `/0-draft` schema 待转正 |
| `agentflow.runtime.turn@1` | M4-TURN-ID, M4-TURN-COMMIT-DIGEST, M4-APPEND-TURN, M4-PROCESSED-SEQ, M4-TURN-DECISIONS | 五元组原子性目前只有进程内模型 |
| `agentflow.runtime.command@1` | M4-COMMAND-ENVELOPE, M4-COMMAND-ID, M4-SLOT-KEY, M4-OUTBOX-ENTRY, M4-DELIVERY, M4-DISPATCH-FENCE, M4-HANDLER | `runtime-command-payload` domain 已登记未消费 |
| `agentflow.runtime.recovery@1` | M5-CHECKPOINT, M5-WRITER-FENCE, M5-OWNER-GENERATION, M5-OWNERSHIP-LEASE | 分布式 lease 属 distributed-runtime@1 profile |
| `agentflow.runtime.worker@1` | M5-ATTEMPT-LEASE | Started Barrier/permit/envelope 字段化 |
| `agentflow.runtime.effect-evidence@1` | M5-EFFECT-RECEIPT, M5-DISPATCH-RECORD, M5-OBLIGATION, M5-RECONCILE-UNKNOWN | secure-runtime@1 profile 输入 |

**结论**：9 个新 SpecificationId 候选；0 个可在 P10 内自行注册。

## 3. RuleId / rule area 影响

1. **OPCODE area 仍阻断（C-4 原样）**：P2 已实证新增 OPCODE area 会修改
   `rule-areas.json`（已注册规范源），触发 Analysis8 快照失配、
   `af-computation` raw_capture 的 `InvalidIdentity` 兼容失败。P10 未解除、
   未绕过；校验器把 “OPCODE area 出现” 直接定义为 RCV-014。
2. 未来 runtime 家族的 must/must_not 规则需要新 area（候选名如 `RUNTIME`），
   与 OPCODE 一样必须先完成 staging 重物化；当前 531 条规则零改动。
3. 规则文本只能引用已物化 AFIDL 的锚点；closure register 的 52 个合同不是
   RuleId，不进入 `rules.json`，也不产生 conformance_refs 义务。

## 4. field_no / case_no 与 ABI 影响

- 22 个事件 payload、11 个 command payload、14 字段 envelope、10 字段 command
  envelope、turn 五元组、checkpoint/lease/fence 结构均无 field_no。正式物化时
  需要在 `abi-numbers.json` 新增 assignment（number 永不复用的既有规则不变），
  预计新增规模为百级 field 行 + 少量 enum_value 行；当前 775 行零修改。
- 13 opcode 的 variant_case 已冻结（`agentflow.semantic.ir@1`
  ComputationBody 1..13），runtime 物化**不得**改动这些 case_no；新 case 只能
  出现在新家族（journal/command/state）内部。
- 5 个 internal decision 与 22 事件的命名不对称（NAMING-1）必须在 AFIDL 中以
  显式 mapping 字段保留，不能借注册“顺手改名”——改名属于 §7 的语义 breaking。

## 5. Staging 快照与 portable golden 的变化点（仅预测，不执行）

| 制品 | 触发条件 | 预测变化 |
|---|---|---|
| 8 个 `g01-*-staging/analysis8-rules.json` 与 `analysis8-specifications.json` | 新 area / 新 RuleId / 新 SpecificationId 注册 | 内嵌 registry 摘要改变；需走 `tools/materialize-native-source-history.py` 的独立授权重物化流程 |
| `spec/conformance/portable-root-export-revalidation/**`（.ace1 golden 与 expected-full） | 同上（其内嵌旧 registry 摘要） | golden 再生成；与 staging 同一授权批次，禁止单独刷新 |
| `spec/conformance/opcode/runtime-golden.json` | 独立 oracle 建成（TODO-ARTIFACT-003 关闭） | 13 条从 draft_blocked 转 frozen；这是 v6 §25.8 的 RC blocking 条件之一 |
| `spec/tables/hash-domains.json` | **无需变化** | 6 个 runtime 相关 domain 已在 14-domain 冻结表内；P10 未新增 domain，未来也应优先复用 |
| `spec/conformance/suites.json` | 新 conformance suite | suite_revision 递增（P2 已有先例 1→2） |

纪律重申：不允许通过刷新 staging/golden 消除注册兼容性错误（任务 §2）；P10
校验器对 staging/golden 的未授权变化只做守卫，不提供修复路径。

## 6. Compatibility Edge / Upcaster 需求

v6 §24.23 的 CompatibilityManifest / Upcaster Registry 当前**不存在**
（TODO-ARTIFACT-006 仍开放）。各合同的兼容性预判：

| 变化类别 | 是否需要 Edge/Upcaster | 说明 |
|---|---|---|
| 全新 runtime AFIDL 家族（§2 九族） | 否（首次发布） | 无既有 wire 消费者；内部 Rust 类型明确 NON-WIRE |
| 内部 `internal_sha2` → 正式 HashV1 迁移 | **是** | journal/turn/state digest 字节会改变；需要版本化 envelope 字段与 dual-verify 过渡期，旧内部 digest 不能被静默重解释 |
| 状态 schema `/0-draft` → `@1` | **是** | checkpoint 恢复路径需要 upcaster；未知 version 的 cache-miss 回退语义必须保留 |
| 事件/决策命名对齐 NAMING-1 | **是** | 任何 wire 改名都需要兼容边；建议 AFIDL 同时保留 machine name 与 prose alias |
| 13 opcode / 22 事件 / 11 命令 / 5 决策集合变化 | 禁止性变更 | 封闭集合漂移被 RCV-008 拦截；v1 内不允许 |

## 7. Runtime Semantic Breaking Change 清单（任务 §7.1）

下列行为一旦在实现层改变即默认语义 breaking，**不得**标为普通重构，未来任何
注册阶段都必须附带 Compatibility Edge：Journal History 形态、StateDigest 构造、
Command Identity 派生、Opcode Transition、Event Payload 解释、Effect Reality
处理（UNKNOWN/NOT_APPLIED 区分）、Run Authority（fence/ownership 线性化）、
Recovery Outcome、Canonical Race Order（gate 窗口与 EventKey 冲突判定）。
P10 对上述九类只做登记与守卫，未改变任何运行时行为。

## 8. 授权矩阵

| 动作 | 授权级别 | P10 状态 |
|---|---|---|
| 新增 runtime AFIDL 家族与 field/case 编号 | 人工授权（AFIDL_NUMBERING） | 未执行 |
| 新 rule area / RuleId 注册 + Analysis8 staging 重物化 | 人工授权（STAGING_REMATERIALIZATION） | 未执行（C-4 保持 BLOCKED） |
| portable golden 再生成 | 与 staging 同批次授权 | 未执行 |
| runtime golden 冻结 | 独立 oracle 建成后授权 | 未执行（全 draft_blocked） |
| durable 后端 / 生产 reducer / 真实 lease 服务 | DurableBackend 授权 + 新 profile 声明环境 | 未执行 |
| 在不改冻结 ABI 前提下可做的工作 | 普通阶段授权 | 本阶段全部工作（内部校验器、登记表、负向测试、影响分析）即属此类：零 registry/ABI/staging/golden 修改 |

## 9. 结论

P10 的所有交付物都落在冻结 ABI 之外：新增能力是**校验与盘点**，不是协议物化。
正式发布路径上最短的依赖顺序为：①Plan/Journal 两族 AFIDL 草案与编号授权 →
②独立 oracle 建设并冻结 runtime golden → ③staging/portable 同批重物化以解除
C-4 → ④durable 后端与 production reducer → ⑤CompatibilityManifest/Upcaster
与 SpecificationReleaseManifest（v6 §25.8 全量 RC 条件）。

---

# P11 附录：Plan/Journal 两候选家族的审批输入（2026-11-05）

> 本节是 P11 的**申请材料**，不执行任何注册。所有数量由
> `spec-check runtime-drafts` 从嵌入草案实际计算（非估算），草案文件位于
> `docs/implementation/drafts/runtime-plan-journal/`。

## A. 编号需求实测（field_no / case_no）

| 家族 | 需求项 | 实测数量 | 说明 |
|---|---|---|---|
| `agentflow.runtime.journal@1`（提案） | envelope record field_no | **15** | v6 §22.5 全字段，含 3 个 acceptance-assigned 与 3 个 optional |
| 同上 | 22 payload variant_case | **22** | 与冻结 JOURNAL_EVENT_FAMILY 一一对应，不新增事件 |
| 同上 | payload record field_no | **39** | 22 变体中 17 个带字段（5 个 unit 变体），参考枚举逐字段统计 |
| 同上 | **合计** | **76** | `journal_numbering_demand()` 机器输出 |
| `agentflow.runtime.plan@1`（提案） | 草案合同记录 | **9** | PlanCore/digest/LockGraph/digest/version/closure/obligation/inputs/publication |
| 同上 | 语义输入字段 | 4 | semantics_version、semantic_ir_digests、lock_graph_digest、component_pins |

正式 AFIDL grammar 强制编号（`1 name: type;` 实证于 `spec/idl/*`），因此草案保持
无编号投影，正式 parser 路径状态为 NUMBERING_REQUIRED；任何临时编号都不会被接受为完成。

## B. 已规范定义 vs 仍缺 machine type 的字段

- **已冻结可直接引用**：22 事件名称集合、11 命令名称、5 决策概念、14 digest domain
  （其中 plan-core/lock-graph/journal-event-payload/runtime-command-payload/
  semantic-execution-state/run-manifest 与本轮相关）、ACE1 grammar、HashV1 公式。
- **仅有参考类型（REFERENCE_TYPE_ONLY，39 字段）**：ComputationOccurrence 键、u32/u64
  标量、TerminalOutcome/EffectReceiptState 枚举、Value/Option<Value>、String 标识符；
  其 wire 类型、基数与 ACE1 编码全部待字段化。
- **完全缺失**：MigrationApplied payload、RunStartRun 系列、dedupe 生产字节布局、
  logical_time/committed_at 的规范时间语义、envelope 多数字段的 digest inclusion 决定。

## C. 参与 HashV1 / 影响 Semantic Identity 的字段

- PlanCore 语义身份仅由 4 个语义输入构成；SourceMap/BuildReport/diagnostic/UI/
  worker/region/credential/physical endpoint 共 9 类对象被机器排除（DCV-014）。
- Journal 当前仅 `event_type` 与 `payload` 进入内部 payload_digest；envelope 级
  inclusion 多为 UNDECIDED，正式冻结前不得生成 canonical digest golden。
- internal_sha2→HashV1 迁移涉及 12 个内部对象（DIGEST_MIGRATION_INVENTORY），全部
  需要版本化迁移与 Compatibility Edge；P11 不改变任何运行时行为。

## D. Registry / Staging / Golden 影响预测（仅预测）

| 触发动作 | 影响制品 | 授权 |
|---|---|---|
| 注册两个 runtime 家族 + 76/9 编号 | `specifications.json`/`abi-numbers.json`/`rules.json` 变化 | AFIDL_NUMBERING |
| 新 Rule area（如 RUNTIME）或 OPCODE area 解冻 | 8 个 g01 staging 的 analysis8 摘要失配、compiler identity 降级（C-4 实证） | STAGING_REMATERIALIZATION（同批含 portable golden 再生成） |
| runtime golden 冻结 | `spec/conformance/opcode/runtime-golden.json` 状态变更、新增 journal/plan oracle | GOLDEN_FREEZE（独立 oracle 建成后） |
| CompatibilityManifest/Upcaster | 新制品（TODO-ARTIFACT-006 仍开放） | 独立发布授权 |

P11 对上述制品的实际修改数：**0**（git 与两机哈希可证）。

---

# P13 附录：Canonical Material 兼容性影响（2026-11-05）

> 仅分析，不执行迁移、不建 Upcaster Registry。分类词汇：
> WIRE_ENCODING_CHANGE / SEMANTIC_IDENTITY_CHANGE / REPLAY_SEMANTICS_CHANGE /
> COMPATIBILITY_EDGE_REQUIRED / UPCASTER_REQUIRED / NORMATIVE_APPROVAL_REQUIRED。

| 变化面（任务 §10） | 影响分类 | 依据 |
|---|---|---|
| PlanCore Payload Edition 变化（edition tag → 正式 AFIDL record） | WIRE_ENCODING_CHANGE + SEMANTIC_IDENTITY_CHANGE | 字节布局与 digest 输入同时改变；ND-01 |
| LockGraph Edge Encoding 变化 | WIRE_ENCODING_CHANGE + COMPATIBILITY_EDGE_REQUIRED | digest 材料布局改变；ND-02 |
| Journal Payload Schema Version 变化 | WIRE_ENCODING_CHANGE + REPLAY_SEMANTICS_CHANGE | 历史 /1-draft 的解释规则需版本化；ND-11 |
| EventId/EventKey 派生变化 | SEMANTIC_IDENTITY_CHANGE + UPCASTER_REQUIRED | 身份命名空间改变；ND-05/ND-06 |
| Dedupe Digest Material 变化 | SEMANTIC_IDENTITY_CHANGE + COMPATIBILITY_EDGE_REQUIRED | 同 key 冲突判定材料改变；ND-10 |
| Logical Time 语义变化 | REPLAY_SEMANTICS_CHANGE + NORMATIVE_APPROVAL_REQUIRED | 当前 UNSPECIFIED，任何裁定都是新语义；ND-07 |
| Event Alias 映射入 wire | WIRE_ENCODING_CHANGE + COMPATIBILITY_EDGE_REQUIRED | NAMING-1 未授权前禁止；ND-12 |
| Replay Behavior 变化 | REPLAY_SEMANTICS_CHANGE | 由 payload/version 变化连带 |
| Historical StateDigest 变化 | SEMANTIC_IDENTITY_CHANGE + UPCASTER_REQUIRED | internal_sha2→HashV1 迁移（12 对象清单 P11） |
| internal_sha2 → Formal HashV1 | WIRE_ENCODING_CHANGE + UPCASTER_REQUIRED | 禁止静默替换；必须版本化 |

结论：P13 范围内全部为**潜在**影响，未发生任何实际编码/迁移；九类语义 breaking
（P10 §7.1）无一被降级为普通重构。正式 Upcaster 仍属 TODO-ARTIFACT-006 未关闭项。
