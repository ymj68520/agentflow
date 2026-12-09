# P3 阶段报告 — Canonical Semantic IR / Compiler / Executable Plan 静态闭包

> **文档编号**：AF-PHASE-P3-COMPILER-PLAN
> **日期**：2026-10-25
> **入口**：`docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`、
> `docs/agent-workflow-architecture-research-v6.md`（§14、§15、§22.2、§22.3、§24.2、§24.3）
> **范围**：仅静态编译/计划闭包。未实现 Journal/Reducer/Worker/Barrier/
> Signal/Timer/Child/Authority 执行；未进入 P4。
> **配套矩阵**：`docs/implementation/spec-coverage.md` §7（P3 追踪行）。

## A. 执行环境

| 项 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（两机一致） |
| 起止 HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（起始=结束；本轮零提交） |
| 本地镜像 | `/home/ymj68520/projects/agentflow`（cargo 1.96.1，预检/迭代用） |
| 主开发机 | `ssh fwq:~/projects/agent-r5g2-linux-validation/workspace`（cargo 1.91.1，正式 gate） |
| P1/P2 变更保留 | 完整保留。**实际核对：20 个文件**（`git status --porcelain` 18 行，其中 `spec/conformance/opcode/` 为目录含 3 个文件 → 17 独立文件 + 3 = 20）。两机逐文件 md5 一致。**差异解释**：P2 消息摘要写 19 是把该目录按 1 条 porcelain 条目计数，P2 报告写 20 是按实际文件计数；本次以 `git status --porcelain` + 目录展开 + 文件哈希实际核对为准（20） |
| P3 新增 | `crates/af-compiler/`（11 个文件）+ `Cargo.toml`/`Cargo.lock` 成员注册；两机 md5 一致 |
| gate 适配层 | `tools/run-thesis-gate.py` 在两机均不可用（缺 `../venvs/linux-primary-v1`、`../cache/cargo-linux-primary-v1`、`../build/linux-primary-v1`；沿用 P1/P2 已记录的偏差）。按政策白名单参数直接执行 cargo：`--locked --offline -j 1`、`RUST_TEST_THREADS=2`、`CARGO_NET_OFFLINE=true` |
| 资源约束遵守 | jobs 1 / test-threads 2 / 离线 / 锁定；无 sudo；未动全局 PATH/toolchain/cache；未重物化 staging/golden；未运行重物化工具 |

## B. 既有实现复用（逐模块）

**原已存在、本轮直接复用（未复制、未第二实现）：**

| 能力 | 既有符号 | 冻结依据 |
|---|---|---|
| Canonical Semantic IR 模型与静态校验（9 项有序检查） | `af_ir::SemanticIrDocument::check` → `CheckedIrDocument`（Phase 3B） | `agentflow.semantic.ir@1`（wire digest 冻结） |
| Scoped Typed Dataflow（支配/分支隔离/资源可见性） | `CheckedIrDocument::analyze_dataflow`（Phase 3C） | 同上 + 冻结 corpus |
| Subflow 接口与目标宇宙 | `af_ir::subflow::{SubflowIrUniverse, SubflowTarget}`（Phase 3D） | 冻结 corpus |
| Canonical 排序 / ACE1 降档 / `SemanticIrDigest` | `af_ir::canonical`（HashV1 "semantic-ir"） | AF-DIGEST-* |
| Resolution Snapshot（fresh resolution、leaf 解析、控制推导） | `af_computation::StaticComputationResolutionSnapshot`、`resolve_computation_leaf`、`derive_workflow_contract_summary`、`InheritedControlObligation` | AF-SEMANTIC-0111..0123 等既有规则 |
| ACE1 / HashV1 / 14 域 registry（`plan-core`、`lock-graph` 预留域） | `af_core::encode`、`af_core::digest` | AF-ACE1-*、AF-DIGEST-*（registry 零改动） |
| 契约行与证明上下文 | `af_contract::{check_contract, component_contract_digest, StaticContractProofContext}` | `agentflow.component.contract@1` |
| P2 机器 opcode 权威 | `af_spec::opcodes::{SheetsFile, FROZEN_OPCODES}` + sheets JSON | P2 制品（未注册，C-4） |
| 语义版本 pin | `ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION`（测试用作冻结语义版本） | Analysis8 staging 链（未触碰） |

**确认不存在、且本轮**不**擅自创造**（与任务 §3「不得创建第二套等价对象」一致）：

- `AuthoringIR`：`plan_lowering` 语义角色已冻结为 `model_missing` /
  `not_formalized`（af-portable orders、af-computation input_source）——保持不存在。
- 完整 `agentflow.resolver-semantics@1` 包语义（eligible-version per edge、
  Yank/Revoked、多版本共存）：无 AFIDL/corpus 机器定义——NOT_IMPLEMENTED。
- `WorkflowVersion` / `DeploymentRevision` 对象：发布阶段对象——NOT_IMPLEMENTED。
- 命名缺口（任务 §3 符号表）的落位：`CanonicalIR`=`SemanticIrDocument`；
  `CheckedIR`=`CheckedIrDocument`；`ResolutionSnapshot`=
  `StaticComputationResolutionSnapshot`；`CompilerSemanticsVersion`=语义版本
  显式输入（`CompilerInput.semantics_version`，须为可解析的精确
  SpecificationId pin）。

**本轮新增（`crates/af-compiler`）：** 6 阶段静态管线、opcode sheet 交叉核验、
三态分析词汇 + 义务模板、内容寻址 LockGraph（subflow 闭包层）、PlanCore
builder + 发布门、CompilerDiagnostic 诊断模型、SourceMap 语义节点段。

## C. 实际文件变更（逐文件）

| 文件 | 改动 | 规范来源 | 测试入口 | 公共 ABI 影响 | Digest/Identity 影响 |
|---|---|---|---|---|---|
| `Cargo.toml` | workspace 成员 + `crates/af-compiler` | — | 全量 gate | 无（成员表非语义 ABI） | 无 |
| `Cargo.lock` | 新成员注册（无新外部依赖版本） | — | `--locked` gate | 无 | 无 |
| `crates/af-compiler/Cargo.toml` | 新 crate；依赖全部为 workspace path（af-core/af-idl/af-semantic/af-ir + 7 个契约行 crate + af-contract/af-computation/af-spec）；dev-dep `serde_json = "1"`（lockfile 既有版本） | — | `tests/static_surface.rs` 依赖集断言 | 无 | 无 |
| `src/lib.rs` | crate 契约文档 + `Stage`（6 阶段枚举）+ 导出 | v6 §14.1/§14.4 | 正例 stages 全序断言 | 新 crate 公共面（非 wire） | 无 |
| `src/diagnostic.rs` | `Severity`（§14.8 四级）、`SemanticLocation`、`CompilerDiagnostic`、crate 本地 kind 常量（**不新分公共错误 ABI 号**） | v6 §14.8 | 正/负例 code/severity 断言 | 新类型，非序列化 | 无（诊断不入任何 digest） |
| `src/verdict.rs` | `StaticVerdict`（§14.6 三态 ← 四态证明映射）、`ObligationSource`、`RuntimeObligationTemplate` | v6 §14.6/§15.7 | 正例义务非空 + 划分完备测试 | 新类型，非序列化 | 无 |
| `src/sheets.rs` | `opcode_sheet_closure`：每 computation ↔ sheet 身份交叉核验；`STATIC_INVARIANT_BINDINGS` 12 条（证据引用 af-ir kind 常量，编译期锚定）；运行时不变量→义务 | v6 §24.21 + P2 sheets | drift 注入测试、划分完备测试 | 无第二版 opcode 注册表（只消费 af-spec 模型） | 无 |
| `src/lockgraph.rs` | `LockGraph::build`：快照 subflow 依赖闭包 → 排序边集 → DFS 无环 + 闭合校验 → `DigestDomain::LockGraph` 内容寻址（**该预留域首次生产使用**） | v6 §24.2 | 内容寻址/替换检测/未闭合负例 | 新类型，非序列化 | **有**：lock-graph 域开始有生产 digest（域 registry 未改） |
| `src/plan.rs` | `CompilerInput`（显式冻结输入）、`compile_static`（6 阶段）、`PLAN_CLOSURE_CONDITIONS`（§8.1 九项，逐条具名证据）、`PlanCore`（builder-only；payload=语义闭包 digest+lock-graph digest+语义版本+契约 pin，**DRAFT 布局**）、`PlanBuild::{Built,Blocked}`、`PublishBlocker`×3、`verify_locked_rebuild`（五段比较） | v6 §24.2/§24.3、§14.5/§14.6/§14.7、任务 §5/§6/§7/§8 | 15 项管线测试 | 新类型；**无序列化面**（static_surface 禁 Serialize/Deserialize） | **有**：plan-core 域首次生产 digest；三 digest 身份分离（SemanticIr/LockGraph/PlanCore） |
| `tests/compiler_pipeline.rs` | 15 项：正例 2、metamorphic 2、入口负例 2、管线负例 3、sheet 绑定 1、负 corpus 扫描 2（79+37 条独立期望）、subflow 闭包 2 | 冻结 corpus + sheets + 冻结语义版本 | `cargo test -p af-compiler` | — | — |
| `tests/static_surface.rs` | 6 项：依赖集/纯度（无 env/fs/time/include）/仅两预留 digest 域/无第二 opcode 注册表/无 runtime truth/无公开序列化 | 各 crate static_surface 惯例 | 同上 | — | — |
| `docs/implementation/spec-coverage.md` | 追加 §7（P3 追踪行 19 条 + §7.1 证据）；§3.3 P3 增量注记；头部状态行更新（append-only，§4/§5 引用不受影响） | 任务 §12 | — | — | — |
| `docs/implementation/phase-spec-p3-compiler-plan-report.md` | 本报告 | 任务 §14 | — | — | — |

**未触碰**（冻结保护清单）：`spec/registry/**`、`spec/tables/rule-areas.json`、
`spec/registry/rules.json`、`spec/registry/specifications.json`、
`spec/conformance/g01-native-source-staging/**`、portable-root-export-revalidation
golden、ACE1/HashV1 行为、af-ir/af-computation/af-spec/af-portable 等既有 crate
源码（本轮对既有 crate 源码改动为**零**）。

## D. 编译器语义闭包矩阵

`IR → Resolution → Type/Scope/Effect → Plan → Digest`：

| 阶段 | 检查 | 实施方式 | 状态 |
|---|---|---|---|
| CanonicalIR | 未知 opcode/第 14 opcode/非法控制结构/未代表对象/跨 Scope 生命周期/loop-carried/ownership | **复用** af-ir `check`（枚举封闭 + 9 项有序校验），管线阶段 `canonical_validation` 强制执行；79 条负 corpus 全量扫过 | 通过（STATIC_VERIFIED） |
| Resolution | 语义引用精确 pin（永不 latest）、schema digest 匹配、契约 digest 封闭、leaf 全维证明 | **复用** `check_semantic_refs`/`check_schema_refs` + `resolve_computation_leaf` + `derive_workflow_contract_summary`；`latest` fail closed（负例） | 通过（复用）；快照内容寻址 PARTIAL（经 LockGraph 层落地） |
| Type/Scope/Effect | 值可用性、支配、sibling 隔离、资源衰减、类型兼容 | **复用** `analyze_dataflow`（37 条负 corpus）+ 契约行证明（复用 af-contract） | 通过（STATIC_VERIFIED，复用） |
| Opcode Sheets | 13 集合/case_no/符号名/ir_variant 与机器投影一致；12 条静态不变量绑定；24 条运行时不变量→义务 | **新增** `opcode_sheet_closure`；drift 注入测试证明可检出 | 通过（IMPLEMENTED） |
| Plan | §8.1 九项关闭条件（逐条证据）、依赖闭包闭合/无环、未解析 pin 拒绝 | **新增** `PLAN_CLOSURE_CONDITIONS` + `LockGraph::build` + plan closure walk | 通过（PLAN_BUILT）；包级 resolver 语义 NOT_IMPLEMENTED（无机器定义） |
| Digest | 三身份分离、确定性、表达字段纯度、SourceMap/报告零污染 | **新增** PlanCore payload（仅冻结输入）+ metamorphic 等值/差异测试 | 通过（PARTIAL：payload 布局 DRAFT，未 GOLDEN_FROZEN，无 wire schema） |
| 义务 | 静态不可判定条件显式化（不伪造运行时授权） | **新增** `RuntimeObligationTemplate` + `RUNTIME_OBLIGATION` 严重级 + publish gate 恒闭 | 通过（义务 IDL BLOCKED，显式 blocker） |

## E. 测试结果

| 命令（两机一致的白名单参数） | 机器 | 结果 |
|---|---|---|
| `cargo fmt --all -- --check` | fwq | **FMT_EXIT=0** |
| `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | fwq | **exit 0**；530 covered + 1 intentionally uncovered = **531 规则**（P2 pin 保持）、0 missing coverage、17 AFIDL 模块、0 交叉引用错误 |
| `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | fwq（1.91.1） | **CLIPPY_EXIT=0**（0 warning） |
| `RUST_TEST_THREADS=2 cargo test --locked --offline --workspace -j 1` | fwq | **TEST_EXIT=0**；**92 个测试目标，550 passed / 0 failed / 0 ignored**（P2 基线 88 目标 / 529 passed → +4 目标 +21 测试均为 af-compiler）；日志 `/tmp/p3-test.log` |
| `cargo test --offline -j 1 -p af-compiler` | 本地 | 21 passed / 0 failed（compiler_pipeline 15 + static_surface 6） |
| `cargo test -p af-core / af-spec / af-ir / af-computation` | 本地 | 全绿（P1 identity 4、P2 opcode sheets 22、af-ir 全部、af-computation 全部——含 Analysis8 staging identity 与 raw_capture 链，无 InvalidIdentity 回归） |
| 本地 clippy（1.96.1） | 本地 | af-compiler 0 warning；既有 crate 的 `unnecessary_sort_by` 等为 1.96/1.91 lint 版本差噪音（P2 已记录），未触碰 |

资源保护实际生效：`-j 1`、`RUST_TEST_THREADS=2`、offline、locked 全程；
未发生超时重跑；guardian/cgroup 适配层缺失维持已记录偏差（正式受监管 gate
记为 BLOCKED，本表为受限环境白名单验证）。

## F. 架构不变量确认

1. **单一 Canonical IR 权威**：仍是 `af-ir`（`SemanticIrDocument`）。af-compiler
   只消费 `check` 产物，未建第二 IR、未建第二 opcode 注册表（static_surface
   测试钉死 `FROZEN_OPCODES` 消费 + 无本地 case 表）。
2. **单一 HashV1**：`af-core::digest` 唯一实现；14 域 registry 零改动；
   `plan-core`/`lock-graph` 为 registry 既有预留域的首次生产使用（测试断言
   其余 11 域名不出现在 af-compiler 源码中）。
3. **13 Opcode 不变**：af-ir 枚举未动；case_no 冻结 ABI 未动；P2 sheets 与
   编译对象双向交叉核验（drift 注入测试）。
4. **ResolutionSnapshot 冻结**：`StaticComputationResolutionSnapshot` 原样复用
   （仍为 process-local identity——未擅自 digest 化）；内容寻址由新增
   LockGraph 层承担并标注 PARTIAL。
5. **Plan 不依赖 mutable latest**：纯核仅读显式输入；`latest`/未 pin 语义版本
   在阶段 1 fail closed（负例测试）；管线不读文件系统/环境（纯度测试）。
6. **SourceMap/BuildReport 不污染 PlanCore Digest**：payload 仅含语义闭包
   digest、lock-graph digest、语义版本、契约 pin 四类冻结输入；诊断与位置
   信息无字段通路（结构保证 + static_surface）。
7. **无 Runtime Truth 新增**：无 Journal/Reducer/RuntimeCommand/Worker/Lease/
   Occurrence 对象（static_surface 词法禁令 + 枚举封闭）。
8. **无 Journal/Reducer 越界**：未实现任何 §13 禁止项；义务只声明、不执行；
   `PlanBuild::Built ≠ publishable`（§14.7 分层由 publish gate 机器化）。

## G. 风险与阻断

- **Analysis8 staging 阻断保持隔离**（C-4 维持）：三项 registry 文件保持
  HEAD 原样；staging 快照、portable golden 未触碰；af-computation 全绿证明
  `current_registered_analysis_edition` 仍为 Registered。AF-OPCODE-0001..0015
  正式注册继续 BLOCKED，等授权重物化。
- **P2 的 28 处 `missing_machine_fields` 原样保留**；13 条 runtime golden 保持
  draft_blocked（TODO-ARTIFACT-003）；P3 未填充任何机器字段。
- **Compiler/Plan 公开 ABI 规范缺口**：PlanCore 无冻结 wire schema（无 AFIDL
  模块）→ 不序列化、不声称稳定 ABI；Obligation 模板无机器 schema → 仅内存
  对象 + 显式 blocker；LockGraph 仅覆盖 subflow 依赖闭包（包级语义未实现）。
  PlanCore payload 字节布局为实现定义 **DRAFT**——已注明不得作为 golden 冻结
  或 wire ABI 使用。
- **无法形成完整 PlanCore 作为规范对象**：由 `publishable()` 的三项机器定义
  blocker 显式承载（义务 IDL / opcode runtime golden / plan-core wire schema），
  无假 Ready。
- **TODO-RETRIEVE-001..004 维持 BLOCKED**：未补写任何会话原文（含
  AgentInstance/AgentSession 基数）。
- **cgroup/guardian 适配层缺失**（两机）：正式受监管 gate 记 BLOCKED；本轮
  验证为白名单参数下的受限环境验证，不冒充正式 gate。
- **次要**：本地镜像 clippy 1.96 对既有 crate 报 5 条版本差 lint 噪音（P2 已
  记录），按政策不修改既有代码；fwq（1.91.1）`-D warnings` 干净。

## H. P4 输入（可直接复用清单）

**对象与接口：**

- `af_compiler::CompilerInput` / `compile_static`：6 阶段静态管线与全量报告
  （诊断/verdicts/obligations/verified_bindings/lock_graph/plan）。
- `af_ir::CheckedIrDocument`（CheckedIR 等价物）+ `SemanticIrDocument::digest`
  （SemanticIRDigest）。
- `af_compiler::LockGraph`（内容寻址依赖闭包）+ `PlanCore`（身份/闭包/契约 pin
  部分——**非**完整规范对象）+ `verify_locked_rebuild`。
- `af_compiler::{StaticVerdict, RuntimeObligationTemplate, CompilerDiagnostic,
  SemanticLocation, PLAN_CLOSURE_CONDITIONS}`。
- `StaticComputationResolutionSnapshot`（含 `resolver_identity()`）与
  `SubflowIrUniverse`（fresh resolution 入口）。
- Conformance 资料：semantic-ir 负 corpus（79）、semantic-dataflow 负 corpus
  （37）、P2 sheets（36 不变量、12 静态绑定）、P2 三层 opcode corpus。

**后续 Pure Reducer / Reference Interpreter 阶段仍缺失的机器字段
（P2/P3 原样保留，未擅自填充）：**

1. 13 opcode 的 microstep transition table（各 sheet `deterministic_microsteps`）。
2. Journal Event payload schema（§22.5 的 22 事件族仅有名字层封闭）。
3. SemanticExecutionState 字段与 Reducer 转移（§22.7/§22.8）。
4. Recovery-closed 判定算法（retry/recovery sheet）。
5. Timer/Child runtime acceptance 细节（timeout/call_subflow sheet）。
6. RuntimeObligationTemplate 的 IDL 与 ObligationInstance 状态机
   （PENDING/SATISFIED/DENIED/EXPIRED，v6 §15.7 仅有枚举名）。
7. plan-core / lock-graph 的 wire schema（AFIDL 模块）与 golden corpus。
8. `agentflow.resolver-semantics@1` 的 eligible-version/Yank/Revoked 机器定义。
9. TODO-RETRIEVE-001..004 的会话原文（含 AgentInstance/AgentSession 基数）。

P4 属 Runtime 阶段（Reducer/Journal/Worker/Barrier）；以上对象在本阶段均未实现、
未声明、未伪造。

---

**阶段结束声明**：P3 交付完成，现在停止。未提交、未 Push、未合并；未进入 P4。
