# LockGraph 入口安全与直接输入可达性审计（P17）

> **文档编号**：AF-LOCKGRAPH-ENTRY-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/entry-surfaces.draft.json`、`edge-identity.draft.json`
> **真实测试**：`af-compiler/tests/lockgraph_direct_input.rs`（D1-D10，11 测试）
> **纪律**：只审计真实源码与真实构造器；不可达即记录断点，不制造生产故障。

## 1. 入口表面 E1-E10（任务 §4.1 十二属性）

| Entry | 符号 | 可见性 | 可达性 | 归一化位置 |
|---|---|---|---|---|
| E1 | `af_compiler::plan::compile_static` | pub fn | PUBLIC_REACHABLE | universe 已去重 |
| E2 | `af_ir::SubflowIrUniverse::insert` | pub fn | PUBLIC_REACHABLE | **本点 sort+dedup** |
| E3 | `af_compiler::lockgraph::LockGraph::build` | pub fn | INTERNAL_REACHABLE（唯一生产调用方是 compile_static） | 仅排序，不去重 |
| E4 | `StaticComputationResolutionSnapshotBuilder` | pub | PUBLIC_REACHABLE | 无 edge 注入 API |
| E5 | `SubflowTarget` 构造器 | 私有，仅 insert 内部 | **STRUCTURALLY_UNREACHABLE** | 去重在组装前完成 |
| E6 | `LockGraph` 构造器 | 私有，仅 build 内部 | **STRUCTURALLY_UNREACHABLE** | 继承上游 |
| E7 | `PlanCore::verify_locked_rebuild` | pub fn | PUBLIC_REACHABLE | 纯比较面 |
| E8 | 测试 fixture 辅助 | test-only | TEST_ONLY_REACHABLE | 走真实 API |
| E9 | `resolver_identity`/`subflow_closure` | pub 只读 | INTERNAL_REACHABLE | 只读派生 |
| E10 | 绕过点搜寻 | 仓库级符号审计 | **STRUCTURALLY_UNREACHABLE**（无第二调用方） | n/a |

仓库级证据：`LockGraph::build` 的生产调用点仅有 `plan.rs:583` 一处；`SubflowTarget` 的唯一构造点是
`af-ir/src/subflow.rs` 的 `SubflowIrUniverse::insert`；`LockGraphFailure` 仅在 `lockgraph.rs` 内部构造。

## 2. D1-D10 直接输入实测（真实构造器，非模拟）

| 测试 | 输入形状 | 可达性 | 真实判定 | 断点/备注 |
|---|---|---|---|---|
| D1 | 空图（空 universe 直调 build） | PUBLIC | ACCEPTED_EMPTY，digest 重复构建稳定 | 无 |
| D2 | B→A 单依赖 | PUBLIC | 边按 target key 排序 | 无 |
| D3 | 完全重复依赖 | **STRUCTURALLY_UNREACHABLE** | 根边仅 1 条依赖；重复 insert 幂等 | `SubflowIrUniverse::insert` sort+dedup；无私有构造器 |
| D4 | 同站点不同 pin | PUBLIC | 2 条依赖全部保留 | 身份是完整 DigestRefValue，绝不按 target 合并 |
| D5 | 同 target 不同约束 | **STRUCTURALLY_UNREACHABLE** | BLOCKED_MISSING_EDGE_CONTRACT | `LockGraphEdge` 仅 target+dependencies 两字段 |
| D6 | 输入重排 | PUBLIC | 根边依赖材料确定相等（根 IR 不同则整图 digest 合法地不同） | 两个排序点 |
| D7 | 自依赖 | **STRUCTURALLY_UNREACHABLE** | 实测命中 NotClosed | 内容寻址不动点：自 pin 不可能等于文档自身 hash；closure 检查先于 cycle DFS |
| D8 | 两节点环 | **STRUCTURALLY_UNREACHABLE** | 实测命中 NotClosed | 无构造顺序能同时满足两个内容 hash pin |
| D9 | 缺失 pin | PUBLIC | NotClosed 失败关闭，码 `lock_graph_construction_failed` | `MissingDependencies` arm 经 builder 不可达（恒 Some） |
| D10 | locked rebuild | PUBLIC | 等输入通过；替换输入 `PlanCoreMismatch::SemanticClosure` | publishable 仍 3 blocker |

`LockGraphFailure::Cycle` 与 `MissingDependencies` 保留为纵深防御 arm，当前无可达构造器
（投影中以 `CYCLE_ARM`/`MISSING_DEPENDENCIES_ARM` 常量留痕）。

## 3. Edge Identity 四项深审（任务 §6，十属性）

| 组件 | P16 状态 | P17 结论 | 证据来源 |
|---|---|---|---|
| `dependency_kind` | UNDECIDED | **BLOCKED_MISSING_SOURCE** | 无 edge-kind 规范词表，LockGraphEdge 无字段；UNSPECIFIED |
| `resolution_constraints` | UNDECIDED | **BLOCKED_MISSING_SOURCE** | v6 §24.2 有 prose（SOURCE_EXPLICIT），resolver-semantics 机器定义未物化；pin 是解析后唯一进入身份的输出 |
| `semantic_qualifiers` | UNDECIDED | **BLOCKED_MISSING_SOURCE** | 规范来源与机器表示双缺失 |
| `source_declaration` | UNDECIDED | **EXCLUDED_WITH_EVIDENCE（限 edge record）** | Phase 3D 派生（SOURCE_DERIVED）；声明塑造上游 SemanticIrDigest，edge 帧只含 digest pin |

`edge_identity_complete()` 恒 false；未决组件由 4 降为 3。NORMALIZE 安全前置
（`normalize_safety_precondition`，LEV-003）：未决组件不得默认相同、不得在正式身份模型去重；
有限子集内的非规范实验仍允许，但不能冻结为 ABI。

## 4. 不可虚构结论的纪律

- D7/D8 没有把 test-only 不可达误报为生产故障，也没有修改 `LockGraph::build` 让测试“通过”；
- 所有 D 测试标记 ACTUAL_P3_OBSERVATION；模拟器仅存在于 af-spec 草案层，LEV-005 守卫证据类别；
- 真实 digest hex 不进入 spec 侧任何投影（只存关系 token）。
