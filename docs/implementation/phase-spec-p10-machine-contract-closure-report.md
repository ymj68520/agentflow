# P10 — Runtime Machine Contract Closure / Conformance Readiness / Release Gate

> **文档编号**：AF-PHASE-P10-REPORT@1
> **日期**：2026-11-05
> **范围**：Runtime Machine Contract 盘点、Normative Source→AFIDL→Registry→Code→
> Test→Golden 追踪、可执行 Runtime Contract Validator、fail-closed Release
> Readiness Gate、staging/compatibility 影响分析、Oracle 缺口矩阵、P9 E2E 覆盖纠偏。
> **定位**：本阶段不扩展 Runtime 概念模型、不物化正式 AFIDL、不触碰冻结制品；
> 交付的是**可运行的规范闭包与发布阻断机制**。所有新制品标记
> `INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED`。
> **完成方式**：PARTIAL/BLOCKED 结项，但校验器、评估器与 40 个正反向测试全部可编译运行。

## A. 环境与 Git

| 项 | 本地（Linux 工作站） | fwq（主开发机） |
|---|---|---|
| Branch | `linux/linux-primary-migration` | 同 |
| HEAD（起止未变，零提交） | `af141eaa3b3c45cb7aad2b76e011ddafb85c7c27` | 同 |
| 工具链 | cargo/rustc 1.96.1 | cargo/rustc 1.91.1 |
| P10 起点基线（实测两机一致） | 166 porcelain（15 tracked + 151 untracked），聚合 md5 `44f9e919cab4dfe1f38876e011ddafb8` | 同 |
| 起点测试基线 | 916 passed / 0 failed / 0 ignored，144 result 行（fwq 后台复跑 EXIT=0 确认） | 同 |
| 资源条件 | `CARGO_NET_OFFLINE=true`、`-j 1`、`RUST_TEST_THREADS=2`、locked | 同 |

P10 新增/修改文件（10 个；无 Cargo.toml/Cargo.lock 变更——新模块全部落在既有
`af-spec` crate，复用其已有 serde/serde_json/sha2 依赖，不引入新包）：

| 文件 | 性质 | 行数 |
|---|---|---|
| `crates/af-spec/src/runtime_contracts.rs` | 新增：52 合同清单 + 封闭词汇绑定 + 6 不变量链 + 冲突/Oracle/E2E 登记 | 2381 |
| `crates/af-spec/src/runtime_validation.rs` | 新增：25 个 RCV 检查、repo 上下文、证据面 | 1156 |
| `crates/af-spec/src/runtime_readiness.rs` | 新增：成熟度评估、P3 词法守卫、JSON 投影 | 429 |
| `crates/af-spec/src/lib.rs` | 修改：注册三个模块（tracked 文件，既有 P 阶段修改之上追加） | — |
| `crates/af-spec/src/bin/spec-check.rs` | 修改：新增 `runtime-contracts` / `runtime-contracts export` 子命令，`check` 行为不变 | — |
| `crates/af-spec/tests/runtime_contracts.rs` | 新增：40 个正/负/故障注入测试 | 590 |
| `docs/implementation/runtime-machine-closure-register.md` | 新增：人类可读闭包登记表 | 208 |
| `docs/implementation/runtime-machine-closure-register.json` | 新增：机器投影（2280 行，测试强制字节一致） | 2280 |
| `docs/implementation/runtime-spec-registration-impact.md` | 新增：注册/staging/兼容影响分析 | 120 |
| `docs/implementation/spec-coverage.md` | 修改：追加 §14（untracked 文档） | +47 |

既有 P1–P9 成果完整保留；未执行 reset/clean/覆盖性同步/Commit/Push/Merge。
P10 净变化：8 个新文件（af-spec 4：3 src 模块 + 1 测试；docs 4：登记表 md/json、
影响分析、本报告）+ 1 个 tracked 修改（spec-check.rs；lib.rs 属基线内既有修改的追加），
porcelain 166→175（untracked 151→159、tracked 15→16）。
聚合 hash 刻意不写入本报告正文（避免自引用），终值见交付消息与两机实测。

## B. Machine Contract Inventory（任务 §4/§5）

### B.1 方法与封闭词汇

- 单一手工数据源：`runtime_contracts.rs` 的 `CONTRACT_INVENTORY`（52 条 `ContractRecord`，
  每条带 §5 要求的全部字段：contract_id / source_sections / normative_status /
  schema_source / schema_version / field/identity/digest/compatibility status /
  code_symbols / tests / golden_status / runtime_dependency / blocking_reason /
  approval_required / next_action，另加 group/title/plane/rule_refs）。
- 六值规范等级封闭：FROZEN_MACHINE_DEFINED（本批 **0**）、NORMATIVE_SEMANTICS_ONLY、
  INTERNAL_MODEL、REFERENCE_ONLY、MISSING、CONFLICTED。DESIGN FROZEN 与 ARTIFACT
  FROZEN 在字段层面严格区分（如 PlanCore 语义冻结但 wire schema 缺失）。
- 组分布（测试钉死）：**M1=9、M2=10、M3=12、M4=12、M5=9，合计 52**。
- 权威平面（v6 §25.6）分布：CANONICAL_WORKFLOW_TRUTH 41、COORDINATION_AUTHORITY 7、
  EXTERNAL_REALITY_EVIDENCE 3、SECURITY_AUTHORITY 1，其余 0。

### B.2 分组结论（逐对象明细见 register.md 与 JSON）

- **M1 Run Baseline/Plan（9）**：PlanCore/LockGraph 是仅有的两个 SOURCE_VERIFIED
  （正式 HashV1 domain `plan-core`/`lock-graph` 已消费，但 payload 是实现 DRAFT）；
  WorkflowVersion、RunManifest 为 MISSING（`run-manifest` domain 登记未消费）；
  P3 三发布 blocker 经独立合同 M1-PUBLISH-GATE 追踪并由 RCV-023 词法守卫保护。
- **M2 Canonical Journal（10）**：envelope 与 v6 §22.5 散文逐字段对应但仅内部结构（P11 §6 审计确认为 **15 字段**；本报告与 P10 register 早期“14 字段”表述为文档缺陷，已在 P11 纠正，代码与 v6 始终一致）；
  EventId/EventKey/JournalSeq 无独立类型（String/u64）；22 payload 名称封闭冻结、
  字段 schema 缺失、runtime golden 全 draft_blocked；NAMING-1 以 CONFLICTED 显式登记。
- **M3 SemanticExecutionState（12）**：ReferenceSemanticState 严格 REFERENCE_ONLY；
  正式 `semantic-execution-state` domain 登记未消费；投影 digest 明确 INTERNAL_SHA256_ONLY，
  不得冒充 StateDigest；状态 schema 为内部 `/0-draft`。
- **M4 AppendTurn/Command/Outbox（12）**：五元组原子性仅进程内 clone-and-swap；
  TurnCommitDigest/CommandId 为内部 SHA-256；11 command 名称封闭、envelope AFIDL 缺失；
  `runtime-command-payload` domain 登记未消费。
- **M5 Recovery/Authority（9）**：P9 RunOwnershipLease 明确标注单进程模型、禁止分布式
  Lease/RPO=0 声称；P8 receipt/dispatch 为进程内证据；UNKNOWN/reconcile 无 golden。

## C. 代码增量（逐文件）

| 文件 | 职责与关键 API | ABI 影响 |
|---|---|---|
| `runtime_contracts.rs` | 8 个封闭枚举 + `ContractRecord` + `CONTRACT_INVENTORY`（52）+ `VOCABULARY_BINDINGS`（4，直接引用 `af_spec::opcodes` 冻结常量）+ `INVARIANT_CHAINS`（6）+ `KNOWN_CONFLICTS`（C-4/NAMING-1）+ `ORACLE_GAPS`（9）+ `E2E_COVERAGE`（8）+ fail-closed duty 表 | 纯新增；无既有符号改名/删除 |
| `runtime_validation.rs` | `RuntimeContractError`（25 变体，稳定 code RCV-001..025 + snake_case kind）、`ValidationContext::repo/permissive_fixture`、`EvidenceSurface::repo`（crate src 词法扫描 + 测试文件/needle 校验）、`validate/validate_repo` | 纯新增；复用 `fs`/`model`/`opcodes`，不注册任何规范 |
| `runtime_readiness.rs` | `MaturityLevel`（6 辅助等级）、`release_blockers/readiness_of/ReadinessSummary`、`verify_publish_gate_source`（RCV-023，无 af-compiler 依赖的词法守卫）、`projection_json/verify_committed_projection`、`e2e_chain_class` | 纯新增 |
| `bin/spec-check.rs` | 新增两条子命令；`check` 路径与输出完全保持（实测 74/531/775/17/0 不变） | 既有命令零行为变化 |
| `tests/runtime_contracts.rs` | 40 测试，负例全部断言具体 RCV code；期望值手写，无被测器自证 | 测试新增 |

Crate DAG 不变：`af-core ← af-idl ← af-spec`，校验器只依赖注册表层与文件系统只读访问，
不反向依赖任何 runtime crate（af-spec 不可能依赖 af-compiler/af-durability，发布门守卫
因此采用源码词法检查而非类型引用）。无新 digest domain、无 ABI number、无 RuleId、
无 SpecificationId 分配；serde 仅用于 af-spec 自有投影（该 crate 本就是注册工具）。

RCV 检查与任务 §6.1 的十五项要求一一对应（RCV-001 唯一名、RCV-002 来源可定位、
RCV-004/017/021 冻结 schema 注册、RCV-005/011 draft 伪装、RCV-006 字段缺口、
RCV-007 unknown variant fail-closed、RCV-008 13/22/11/5 drift、RCV-009/010 digest
纪律、RCV-012 draft golden、RCV-013 证据、RCV-014 未授权注册/staging 变更、
RCV-015 冲突显式、RCV-016 不变量链、RCV-018 RuleId、RCV-019/020/023/024/025）。

## D. Journal / State / Command 闭包

| 领域 | 已机器核验 | 非规范草案 | 仍 BLOCKED（不可安全物化的字段） |
|---|---|---|---|
| Journal | 15 字段 envelope 与 v6 §22.5 对应（P11 审计纠正）；RunStarted seq=1；gate 窗口；EventKey duplicate/conflict；22 名封闭；unknown variant fail-closed（crash_11 证据） | envelope/key/dedupe 的内部编码与 `/1-draft` 投影 | EventId/Key/Seq 独立类型、payload field_no、HashV1 迁移、独立 journal golden |
| State | materialize(Plan,Baseline,J) 唯一变异路径；13 InstanceKind；五项决策 exact-compare；mailbox 单次消费；scope 无环等 14 不变量 | ReferenceSemanticState（REFERENCE_ONLY）、内部 `/0-draft` schema、投影 digest | SemanticExecutionState AFIDL、正式 StateDigest 的 canonical bytes、wire 级状态快照 |
| AppendTurn/Command | 五元组原子提交（mid-turn crash 无部分提交）；11 command 封闭；ACK≠fact；tombstone；CommandId failover 不变 | TurnKey/TurnCommitDigest/Outbox 内部编码、command draft@1 | TurnId wire、TurnCommitDigest 算法冻结、RuntimeCommandEnvelope 十字段 AFIDL、durable outbox/handler 协议 |

所有 BLOCKED 项在 register 中均带 `blocking_reason` 与 `approval_required`，校验器对
无理由缺口直接 RCV-006 拒绝；不存在“字段缺失但被忽略”的路径。

## E. Conformance / Oracle

- **既有 GOLDEN_FROZEN（未改动）**：ACE1/digest 向量、semantic IR/静态 schema corpus、
  spec-registry corpus、opcode static-cases 与 65 场景（33 可执行/32 draft-blocked）。
- **DRAFT/内部层**：P5 crash matrix、P6/P7/P8/P9 E2E 全部 INVARIANT_VERIFIED/
  SECURITY_GATE_TESTED；runtime-golden.json 13/13 draft_blocked（TODO-ARTIFACT-003）。
- **Oracle 缺口矩阵（9 类，register §8 全文）**：4 BLOCKED（runtime ACE1、canonical
  digest、runtime command、semantic state/StateDigest）、5 INTERNAL_ONLY（id 派生、
  journal 历史、decision、recovery outcome 等）。无独立 oracle 的 case 一律不得冻结，
  P4 参考解释器输出不自动成为 golden（v6 §24.22 纪律由 RCV-012/RCV-019 强制）。
- 验证类词汇（STATIC_VERIFIED/REFERENCE_EXECUTABLE/INVARIANT_VERIFIED/
  COORDINATION_SEGMENT_VERIFIED/GOLDEN_FROZEN/DURABLE_VERIFIED/PRODUCTION_VERIFIED）
  封闭；无后端时出现后两类声称即 RCV-025。

## F. Staging / Compatibility（仅分析，未执行）

- C-4 保持 BLOCKED：OPCODE area 注册会改动 `rule-areas.json` 并使 8 个
  `g01-*-staging` 的 analysis8 固定摘要与 portable-root-export golden 失配；
  校验器把 OPCODE area 出现、runtime-wire family 注册、golden 非 draft_blocked
  全部定义为 RCV-014（三条负例实测可触发）。
- 预测 9 个待注册 SpecificationId 家族、百级 field_no 需求、6 个已登记可复用的
  runtime HashV1 domain（无需新增 domain）；CompatibilityManifest/Upcaster 尚不存在
  （TODO-ARTIFACT-006），internal_sha2→HashV1 与 `/0-draft→@1` 迁移预判需要 Edge/Upcaster。
- §7.1 九类语义 breaking（Journal History、StateDigest、Command Identity、Opcode
  Transition、Event Payload 解释、Effect Reality、Run Authority、Recovery Outcome、
  Canonical Race Order）在 impact 文档逐类登记，本阶段零行为变更。
- 冻结制品零修改已由基线哈希与 `git status` 双向证明；staging/golden 刷新路径只描述、不执行。

## G. Release Gate（非法 Ready 必须被拒绝）

评估规则 fail-closed：MISSING/CONFLICTED 永远 RELEASE_BLOCKED；INTERNAL/REFERENCE
成熟度上限 DRAFT_ARTIFACT；NORMATIVE_SEMANTICS_ONLY 达 SOURCE_VERIFIED 需来源+测试；
FROZEN_MACHINE_DEFINED 必须同时具备注册 AFIDL、字段冻结、GOLDEN_FROZEN、
FROZEN_COMPATIBLE 与（RUNTIME_VERIFIED 还需）durable backend。全工作区测试通过不改变
任何合同等级。

repo 实测汇总（两机二进制输出一致）：

| level | 数量 |
|---|---|
| RELEASE_BLOCKED | 3（M1-WORKFLOW-VERSION、M1-RUN-MANIFEST = MISSING；M2-EVENT-NAMING-MAP = CONFLICTED） |
| SOURCE_VERIFIED | 2（M1-PLAN-CORE、M1-PLAN-LOCKGRAPH） |
| DRAFT_ARTIFACT | 47 |
| MACHINE_REGISTERED / CONFORMANCE_FROZEN / RUNTIME_VERIFIED | 0 / 0 / 0 |
| **聚合** | **RELEASE_BLOCKED** |

负向证明：伪造 frozen（RCV-004/019/020/021）、draft 提权（readiness 断言内部模型
永不超过 DRAFT_ARTIFACT）、backend flag 也无法提权内部模型、P3 `publishable()`
三 blocker 词法守卫（RCV-023）均有专门测试；P3 发布门未被绕过、未被修改。

## H. P9 集成覆盖纠偏（任务 §9）

- `P9-CHAIN-A` 在 E2E_COVERAGE 中明确标记为 **COORDINATION_SEGMENT_VERIFIED**
  （governance→HFQ→placement→capacity reservation，止于 worker/effect/journal 之前），
  测试 `p9_chain_a_is_a_coordination_segment_not_full_e2e` 钉死；任何 P4–P9_E2E_VERIFIED
  声称在当前机器定义缺口下都不成立。
- 既有 P6/P7/P8 E2E 已通过复用 P5 store/P4 reducer 形成多阶段 INVARIANT_VERIFIED 链；
- 补查结论：完整 wire 级 P4–P9 E2E 被 M2/M4 AFIDL 缺失与 durable 后端阻断，未制造假适配层；
  全表无 DURABLE_VERIFIED/PRODUCTION_VERIFIED（RCV-025 守卫）。

## I. 测试与资源监护

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | EXIT 0 | EXIT 0（FMT_OK） |
| `spec-check check`（locked/offline/-j1） | EXIT 0：74 specifications、531 rules（530 covered + 1 intentional）、775 ABI、17 AFIDL、0 error | EXIT 0，输出一致（日志 `/tmp/p10-fwq-spec-check.log`） |
| `spec-check runtime-contracts` | EXIT 0：52 合同、6 链、0 error、聚合 RELEASE_BLOCKED、P3 gate closed、projection in sync | EXIT 0，输出一致（`/tmp/p10-fwq-rc.log`） |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | EXIT 0 | EXIT 0（`/tmp/p10-fwq-clippy.log`） |
| `RUST_TEST_THREADS=2 cargo test --workspace -j 1` | **956 passed / 0 failed / 0 ignored，145 result 行，EXIT=0**（日志 `/tmp/p10-full-test-local.log`） | **956 passed / 0 failed / 0 ignored，145 result 行，EXIT=0**（日志 `/tmp/p10-fwq-full-test.log`；含强化后测试文件的 af-spec 复跑 84/84 通过） |

af-spec 本 crate：5 单元 + 10 abi + 3 spec-registry + 22 opcode + 4 repo_check +
**40 runtime_contracts** = 84 测试。全工作区相对 P9 基线 916→956，净增正好 40，
result 行 144→145（新增一个测试目标文件，无新 crate）。

**三层状态严格区分**：① Cargo 白名单验证通过（本表）；② guardian/cgroup 监护运行——
**未执行**（适配层自 P5 起缺失，未获恢复授权）；③ 受监管正式 Gate 通过——**不可标记**，
维持 BLOCKED。本阶段所有结论仅属第①层。

## J. 架构不变量

1. 无新 Truth Plane：52 合同全部归入 v6 §25.6 既有七平面或 CROSS_CUTTING；校验器/登记表
   是 spec tooling，不持有运行时状态。
2. 封闭集合零漂移：13 opcode、22 event、11 command、5 decision 由 RCV-008 与
   `opcodes.rs` 既有检查双重保护；未新增任何变体。
3. 无新 digest domain：14-domain 注册表原样；内部 `internal_sha2` 与正式 HashV1 的界限
   由 RCV-009/010 机器强制，6 个 runtime domain 的“登记未消费”状态如实记录。
4. 冻结制品零修改：Analysis8 staging、portable golden、`spec/registry/**`、rule-areas、
   ABI、ACE1/HashV1、P2 draft_blocked、P3 publishable 全部保持；git 仅新增 af-spec 模块、
   测试与 docs，tracked 修改仅 af-spec 两个文件。
5. 无第二套注册系统：新能力是 `spec-check` 的子命令与同 crate 模块，复用既有 fs/model/
   opcodes/error 基础设施。
6. 无 Production/Durable 声称：RCV-025 与 readiness 上限共同封死；P9 单进程模拟未被升级表述。

## K. 风险与阻断

- **正式机器协议大面积缺失**：52 合同中 0 个 FROZEN_MACHINE_DEFINED；Journal/Turn/Command/
  State 的 wire AFIDL、field_no、canonical digest 算法、独立 golden 全 blocked。
- **真实持久化**：无已批准存储引擎，Production Journal DB / Production Reducer / durable
  outbox / 跨进程 lease / 复制与 RPO 全部 BLOCKED；P5–P9 均为进程内模型。
- **Run Admission / StartRun 幂等**：CanonicalStartRunRequest、StartRunIdempotencyKey 未物化。
- **Effect Security 正式化**：P8 grant/obligation/receipt 的 AFIDL 与 secure-runtime profile 缺失。
- **Audit/Incident plane**：v6 §24.20 的 AuditStream/Incident 无任何实现。
- **Compatibility**：CompatibilityManifest/Upcaster Registry 不存在（TODO-ARTIFACT-006）。
- **C-4 / NAMING-1 / TODO-RETRIEVE-001..004**：维持显式开放；guardian/cgroup 适配层缺失；
  `distributed-runtime@1` 无声明环境。
- 资源门禁：所有验证受 RLIMIT/单任务/-j1 约束，本阶段未触发越界。

## L. 后续实施输入（按依赖顺序）

| 候选 | 分类 | 前置/授权 |
|---|---|---|
| Journal envelope + 22 payload AFIDL（复用 `journal-event-payload` domain，定义 canonical bytes） | **APPROVAL_REQUIRED** | SpecificationId/field_no 授权；独立 oracle 建设 |
| PlanCore/LockGraph wire AFIDL（payload 已在代码中定型，最接近就绪） | **APPROVAL_REQUIRED** | AFIDL 编号；同时关闭 M1-PLAN-CORE 部分 blocker |
| RuntimeCommandEnvelope + Outbox/Handler AFIDL | **APPROVAL_REQUIRED** | 编号授权；durable handler 语义评审 |
| SemanticExecutionState AFIDL + 正式 StateDigest | **BLOCKED** | 先冻结 canonical state bytes 与状态 schema @1 |
| TurnCommitDigest/CommandId 正式化（internal_sha2→HashV1） | **BLOCKED** | 需要 Compatibility Edge/Upcaster（TODO-ARTIFACT-006） |
| Analysis8 staging + portable golden 同批重物化以解除 C-4、注册 OPCODE area | **APPROVAL_REQUIRED** | STAGING_REMATERIALIZATION 独立授权批次 |
| runtime golden 从 draft_blocked 转 frozen（TODO-ARTIFACT-003） | **BLOCKED** | 独立 Reference Oracle 建成后授权 |
| Durable Journal Backend / Production Reducer | **BLOCKED** | DurableBackend 授权 + 新 profile 声明环境 |
| 分布式 RunOwnershipLease / 跨区域 ingress（distributed-runtime@1） | **BLOCKED** | 真实复制、RPO 证据与 profile 环境 |
| Projection 层公共 SDK/CLI（只读状态投影，不产生语义变异） | **READY**（仅限只读投影 API） | 普通阶段授权；不得新增写路径 |
| 本 P10 校验器扩展（新增合同/链/负例） | **READY** | 沿用本阶段模式，受 EXPECTED_CONTRACT_COUNT 漂移评审约束 |

**P10 在此停止。未授权不执行 Commit/Push/Merge、staging 刷新、golden 冻结、发布门开放，
不自行进入 P11。**
