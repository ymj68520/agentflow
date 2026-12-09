# P11 — Plan / Journal Machine Contract Materialization Preparation & Independent Oracle

> **文档编号**：AF-PHASE-P11-REPORT@1
> **日期**：2026-11-05
> **范围**：Plan/Journal 两个候选家族的未注册机器合同草案、Draft Parser/Validator、
> 独立 Conformance Oracle 准备、跨合同一致性、P10 发布门集成。
> **定位**：不执行正式 Specification/Rule/ABI 编号注册，不更新冻结快照，不解除
> Production 发布门；所有新制品 `NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE`。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b3c45cb7aad2b76e011ddafb85c7c27` | 同 |
| P11 起点基线（实测两机一致；聚合 hash 不入报告正文，见 P10 交付消息与两机实测） | 175 porcelain（159 untracked + 16 tracked），956 passed / 0 failed / 0 ignored，145 result 行 | 同 |
| 资源条件 | `CARGO_NET_OFFLINE=true`、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

P11 新增/修改（无 Cargo.toml/Cargo.lock 变更，无新 crate，复用 af-spec 既有 serde/sha2 依赖）：

| 文件 | 性质 |
|---|---|
| `crates/af-spec/src/runtime_drafts.rs` | 新增：草案词汇表、15 envelope 字段、22 payload 草案、7 NAMING-1 别名、9 Plan 草案、12 行 digest 迁移清单、编号需求计算、JSON 模型/导出/Parser、DCV-001..018、CC-1..CC-12 跨合同规则 |
| `crates/af-spec/src/runtime_oracle.rs` | 新增：21 个独立 oracle case（STATIC×7/NEGATIVE×8/INVARIANT×4/EXACT_DRAFT×2）、OCV-001..008、JSON 投影与 parser |
| `crates/af-spec/src/runtime_contracts.rs` | 修改：M2-JOURNAL-ENVELOPE 标题/阻断原因 14→15（审计纠正），52 合同 ID 与状态不变 |
| `crates/af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：注册两个模块；新增 `runtime-drafts` 与 `runtime-drafts export {journal|plan,oracle}` 子命令，既有 `check`/`runtime-contracts` 行为不变 |
| `crates/af-spec/tests/runtime_drafts.rs` | 新增：43 个正/负/篡改测试，负例全部断言具体 DCV/OCV/RCV code |
| `docs/implementation/drafts/runtime-plan-journal/{plan-family,journal-family,oracle-cases}.draft.json` + README | 新增：3 个草案 bundle（字节级测试钉死），位于 `spec/idl` 之外，规范性 AFIDL parser 不编译 |
| `runtime-machine-closure-register.{md,json}`、`runtime-spec-registration-impact.md`、`spec-coverage.md`、P10 报告 | 修改：14/15 纠正与 P11 增补（§11/§15/附录 A–D） |

未执行 reset/clean/覆盖性同步/Commit/Push/Merge；终态 hash 见交付消息（不入报告正文，避免自引用）。

## B. Normative Source 审计

### B.1 JournalEventEnvelope 14/15 差异核对（任务 §6，第一项强制差异检查）

- v6 §22.5 逐字列出 **15 个字段**：event_id, event_key, run_id, execution_epoch,
  journal_seq, event_type, payload_schema_version, logical_time, source, target,
  causation, payload, payload_digest, dedupe_digest, committed_at。
- `af_durability::JournalEventEnvelope` 实测**同 15 个字段、同顺序**；其中
  `logical_time`/`causation`/`committed_at` 为 Option，`event_id`/`journal_seq`/
  `logical_time`/`committed_at` 为 acceptance-assigned。
- **结论：规范与代码无冲突（SPECIFICATION_RELEASE_INCONSISTENCY 不成立）；P10 报告、
  register 与 spec-coverage 中的“14 字段”是文档计数缺陷**，已全部纠正，嵌入清单的
  JSON 投影重新导出并保持字节一致性测试通过。
- 即使不参与语义身份的字段（如 committed_at）也在草案中保留，未删除任何 v6 字段；
- 不确定的类型/基数/digest inclusion 全部标 BLOCKED（每个字段带 blocker 文本，DCV-006 强制）。

### B.2 其他来源结论

- AFIDL grammar 实证要求编号（`record` 内 `1 name: type;`），故正式 parser 路径标记
  NUMBERING_REQUIRED，草案走独立 Draft Parser（serde `deny_unknown_fields`）。
- 22 事件名以 `af_spec::opcodes::JOURNAL_EVENT_FAMILY` 为唯一机器依据，未据 v6 §24.5
- 散文另建竞争性 registry；NAMING-1 的 7 对差异以别名表显式映射，`wire_alias_authorized=false`。
- Plan 侧依据真实 `af_compiler` 能力：PlanCore 五字段、`plan_core_payload` 四语义输入、
  两个 edition tag（`af-compiler/{plan-core,lock-graph}-payload@1`，实现 DRAFT）。

## C. 代码与机器制品（逐文件）

| 制品 | 内容 | 关键机器面 |
|---|---|---|
| `runtime_drafts.rs` | 8 个封闭枚举 + 4 类嵌入常量 + 3 个 bundle 导出 + Parser + 18 DCV + 12 CC | 全部无副作用、只读 registry/文件 |
| `runtime_oracle.rs` | 4 类断言（无 GoldenFrozen 变体）、21 case、8 OCV、bundle 导出/parser | provenance 仅 NORMATIVE_DERIVATION/FROZEN_CORPUS_REUSE |
| `journal-family.draft.json`（934 行） | 15 envelope + 22 payload（39 参考字段）+ 7 别名 | `deny_unknown_fields`，篡改即 DCV-001/002/007/008/009/012 |
| `plan-family.draft.json`（191 行） | 9 Plan 草案合同，含 digest domain 与兼容影响 | 注册即 DCV-003 的守卫已测试 |
| `oracle-cases.draft.json`（388 行） | 21 case，全部 `has_expected_bytes=false` | 任何 golden 声称触发 OCV-003 |
| `spec-check runtime-drafts` | 嵌入校验 + oracle 校验 + 三 bundle 同步 + 未注册守卫 + P10 门聚合 + 编号需求输出 | EXIT 0 仅在全部为 0 error 且聚合 RELEASE_BLOCKED 时 |

编号需求由代码计算（任务 §12，非估算）：journal **76** = 15 envelope field_no +
22 event variant_case + 39 payload field_no；plan **9** 草案记录。

## D. PlanCore / LockGraph

- 已确定：PlanCore 语义身份 = semantics_version + semantic_ir_digests +
  lock_graph_digest + component_pins（四者全部进入 plan-core payload）；LockGraph 独立
  lock-graph domain，两身份不共用（`plan_digest_domains_are_the_registered_pair`）。
- 未决：两个 payload 的 edition tag 是实现 DRAFT，canonical bytes 未冻结，无独立
  digest golden（PLAN-DRAFT-*-DIGEST 的 oracle_readiness=BLOCKED）。
- 非语义排除机器化：SourceMap、BuildReport/CompileReport、CompilerDiagnostic、UI、
  WorkerId、RegionId、CredentialLease、physical endpoint、capacity 共 9 类，DCV-014/CC-9 守卫。
- P3 发布阻断原样：`publishable()` 源码未改，三 blocker 由 RCV-023 与
  PLAN-DRAFT-PUBLICATION-CONSTRAINTS 双重追踪；P11 只增加诊断证据，未开门。

## E. Journal Envelope

- 字段级映射：15 字段全部带 requiredness/cardinality/internal type/identity role/
  digest inclusion/acceptance 标记与 blocker；EventId/EventKey/JournalSeq 三角色
  由 DCV-013 强制不可合并，run_id/execution_epoch 共享 RunEpochBinding 角色（合法重复）。
- Canonical/noncanonical 元数据：4 个 canonical-only 字段（event_id/journal_seq/
  logical_time/committed_at）标 acceptance-assigned；Candidate 携带任一字段即 DCV-012，
  且 `ExternalSemanticCandidate` 本身不含这些字段（P5 构造保证）。
- Candidate 边界（§6.2）：外部输入不得自带 JournalSeq/EventId/LogicalTime/CommittedAt/
  writer authority，已在草案与测试中机器化。
- payload_digest 当前为内部 SHA-256（Debug 编码），正式目标 domain
  `journal-event-payload` 已注册但未消费；dedupe_digest 无对应 domain，迁移清单第 1–4 行追踪。

## F. 22 Event Payload（逐项）

完整逐项表在 `journal-family.draft.json` 与 `EVENT_PAYLOAD_DRAFTS`。汇总：

| 维度 | 结论 |
|---|---|
| 名称集合 | 与冻结 22 族逐元素相等（family_position 1..22）；第 23 种/重复/删名均 DCV-008 |
| 字段现状 | 5 个 unit 变体（RunStarted/RunPauseRequested/RunResumeRequested/RunCancelRequested/MigrationApplied）；17 个带字段，共 39 个参考字段，全部 REFERENCE_TYPE_ONLY，无一 NORMATIVE_TYPE_KNOWN（CC-12 强制） |
| 缺失追踪 | 每变体带 fields_missing 与 blocker；MigrationApplied 最薄（schema_status=MISSING） |
| 别名 | 7 对 NAMING-1 全部映射到冻结机名，prose alias 出现在线事件位置即 DCV-009；ACK/Heartbeat/Progress/WaitMatched/TimerScheduled 不在 22 族（测试钉死） |
| 决策事件 | RetryDecision 等 5 概念经 DECISION_EVENT_MAP 对齐（CC-7），不对称命名只作映射不新增 variant |
| Conformance | 名称层 GOLDEN 复用 P2 静态 corpus；shape 层无 golden，runtime-golden 保持 draft_blocked |

## G. Oracle

- 层次（§9.1）落地为封闭四枚举 STATIC/NEGATIVE/INVARIANT/EXACT_DRAFT，**不存在
  GOLDEN_FROZEN 断言类型**；21 case 全部 `has_expected_bytes=false`。
- 独立性：provenance 仅允许 NORMATIVE_DERIVATION（直接来自 v6/SPEC 条文）与
  FROZEN_CORPUS_REUSE（复用 P1/P2 独立生成的既有 corpus）；reviewer 一律
  INDEPENDENT_DRAFT；无任何 `expected = current_implementation(input)` 路径。
- 覆盖：EXACT_DRAFT 仅 2 例（HashV1 公式结构、domain 分离），明确 freeze-blocked；
  NEGATIVE 8 例覆盖 23rd event、alias 伪造、candidate 伪造、未知字段、身份合并、
  ACK 入 journal、SourceMap/物理字段入 plan。
- freeze 资格：BLOCKED 或 ELIGIBLE_WHEN_DEPENDENCY_LANDS，后者也不构成 P11 冻结。

## H. Validator / Readiness

- 实测 `spec-check runtime-drafts`：embedded draft errors **0**、oracle errors **0**、
  bundle sync errors **0**、两家族未注册、P10 聚合 **RELEASE_BLOCKED**、
  MACHINE_REGISTERED **0**。
- 故障注入（43 测试）：缺字段/加字段/改 marker/伪造 acceptance/23rd event/重复事件/
  alias 授权/未注册 domain/家族非法注册/篡改磁盘 bundle 等均断言具体 code；期望值手写。
- P10 集成：52 合同 ID 与六值状态枚举零改动；ReadinessSummary 聚合在草案存在时仍为
  RELEASE_BLOCKED（`p10_readiness_gate_stays_release_blocked_with_drafts`）。
- 12 条跨合同规则 CC-1..CC-12 在嵌入数据上全过，每条在测试或负例中有可追踪对应。

## I. Compatibility / Registration

- 注册申请材料：journal 家族 76 个编号需求、plan 家族 9 条草案记录（impact 附录 A 实测表）。
- Registry digest 影响：正式注册将改 specifications/abi/rules；OPCODE/RUNTIME area 仍受
  C-4 阻断（Analysis8 staging + portable golden 同批重物化前置），P11 对这些文件修改数为 0。
- 兼容边预判：internal_sha2→HashV1（12 对象）、/0-draft→@1、命名 alias 入 wire 均需要
  Compatibility Edge/Upcaster（TODO-ARTIFACT-006 未关闭）；§7.1 九类语义 breaking 无行为变化。
- 授权清单：AFIDL_NUMBERING（草案转正式）、STAGING_REMATERIALIZATION（C-4）、
  GOLDEN_FREEZE（oracle 冻结）、DURABLE_BACKEND（后续阶段）；P11 未取得任何一项。

## J. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | EXIT 0（FMT_OK） | EXIT 0（FMT_OK） |
| `spec-check check` | EXIT 0：74/531/775/17/0 不变 | EXIT 0，输出一致（`/tmp/p11-fwq-check.log`） |
| `spec-check runtime-contracts` | EXIT 0：52 合同 0 error、聚合 RELEASE_BLOCKED、投影 in sync | EXIT 0，输出一致（`/tmp/p11-fwq-runtime-contracts.log`） |
| `spec-check runtime-drafts` | EXIT 0：0/0/0 error、21 oracle、编号需求 76/9 | EXIT 0，输出一致（`/tmp/p11-fwq-runtime-drafts.log`） |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | EXIT 0 | EXIT 0（`/tmp/p11-fwq-clippy.log`） |
| `RUST_TEST_THREADS=2 cargo test --workspace -j 1` | **999 passed / 0 failed / 0 ignored，146 result 行，EXIT=0**（`/tmp/p11-full-test-local.log`） | **999 passed / 0 failed / 0 ignored，146 result 行，EXIT=0**（`/tmp/p11-fwq-full-test.log`） |

af-spec 本 crate 测试数：5 单元 + 10 abi + 3 spec-registry + 22 opcode + 4 repo_check +
40 runtime_contracts + **43 runtime_drafts** = 127（较 P10 的 84 净增 43）。
三层状态：① Cargo 白名单验证通过；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。

## K. 架构不变量

1. PlanCore 语义身份不受 UI/物理字段污染：9 类排除对象 + DCV-014/CC-9 机器强制。
2. Journal 仍是唯一 Semantic Truth：草案只描述 envelope/payload，不引入第二状态源。
3. Candidate ≠ Fact：4 个 canonical-only 字段 acceptance 保护 + DCV-012。
4. EventId ≠ EventKey ≠ JournalSeq：三字段三角色，DCV-013。
5. 22 事件名不变：与冻结常量逐元素绑定，RCV-008 + DCV-008 双保险。
6. HashV1 14 domain 不变：零新增，内部 sha2 与正式 domain 界限由 DCV-010/011 与迁移清单维持。
7. P3 发布门未绕过：`publishable()` 未改，RCV-023 与草案合同双追踪。
8. P10 Readiness 未错误放行：MACHINE_REGISTERED=0，聚合 RELEASE_BLOCKED。
9. 无未授权正式注册：两家族不在 74 个 SpecificationId 中，注册尝试触发 DCV-003/RCV-014。
10. 冻结 registry/staging/golden 零修改：git 与两机哈希证明；草案全部位于 docs/drafts。

## L. 风险与阻断

- 字段级 AFIDL 未注册：76+9 编号需求全部待授权；39 个 payload 参考字段无 wire 类型。
- PlanCore/LockGraph payload layout 未冻结；Journal payload/canonical bytes 未冻结，
  独立 runtime oracle 不能产出 expected digest（21 case 全部非 golden）。
- P2 C-4、NAMING-1、P3 三发布 blocker、TODO-RETRIEVE-001..004、guardian/cgroup、
  Production Reducer/Durable Backend、distributed-runtime@1 声明环境全部维持。
- MigrationApplied 等薄 payload 的规范字段近乎空白，是后续 journal AFIDL 的最大单点缺口。

## M. 下一阶段输入（依赖序）

1. **READY（不改冻结规范）**：扩展 Draft Validator/新草案合同/只读投影与负例；P11 同类工作。
2. **APPROVAL_REQUIRED（AFIDL_NUMBERING）**：journal envelope + 22 payload AFIDL（76 编号）、
   plan 家族 AFIDL（9 记录）、obligation template AFIDL（联动 P3 blocker 1/3）。
3. **APPROVAL_REQUIRED（STAGING_REMATERIALIZATION）**：解除 C-4，同批重物化 Analysis8
   与 portable golden，再注册新 rule area。
4. **APPROVAL_REQUIRED（GOLDEN_FREEZE）**：独立 oracle 建设后冻结 runtime golden
   （TODO-ARTIFACT-003），关闭 P3 blocker 2/3 之一。
5. **BLOCKED（Durable Backend）**：durable journal/outbox/lease、真实存储迁移与 Upcaster。
6. **BLOCKED（Production Reducer + Run Admission）**：生产 reducer、CanonicalStartRunRequest、
   RunManifest/StartRun 幂等协议。

**P11 在此停止。未授权不执行 Commit/Push/Merge、正式 AFIDL/ABI 注册、staging 刷新、
golden 冻结、真实外部连接，不自行进入 P12。**
