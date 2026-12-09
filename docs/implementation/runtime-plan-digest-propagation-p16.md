# 真实 P3 Digest 传递链验证（P16）

> **文档编号**：AF-DIGEST-PROP-P16@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-contract-alignment/digest-propagation.draft.json`
> **测试**：`af-compiler/tests/compiler_pipeline.rs::p16_real_digest_propagation_*`
> **纪律**：真实编译器为 Actual；模拟器仅作差异说明，不冒充 P3 digest（ACV-007）。

## 1. 验证链路

`Dependency Edges → SubflowIrUniverse（sort+dedup）→ LockGraph Canonical Material → LockGraphDigest
→ PlanCore.lock_graph_digest → plan_core_payload → PlanCoreDigest → verify_locked_rebuild`

每个 observation 内断言 `plan.lock_graph_digest() == graph.digest()`，证明传递链环环相扣。

## 2. G-A/G-B/G-C 真实 Fixture（独立 universe）

| Fixture | 构造 | 根边依赖材料 | LockGraphDigest | PlanCoreDigest |
|---|---|---|---|---|
| G-A | B 单次 CALL_SUBFLOW → A | `[A]`（1 条） | 基线 | 基线 |
| G-B | SEQUENCE 两个相同 CALL_SUBFLOW → A | `[A]`（universe 去重，1 条） | 与 G-A **EDGE_MATERIAL_EQUAL**，整体 digest **DIFFERENT** | **DIFFERENT** |
| G-C | 两个不同 pin A、C | `[A, C]`（2 条，不合并） | **DIFFERENT** | **DIFFERENT** |

## 3. 对任务 §5.1 十问的实测回答

1. **重复边是否改变真实 LockGraphDigest？** 不改变根边材料：精确重复在 universe 插入期去重；
   但 G-A/G-B 是不同根 IR，整图 digest 不同（EDGE_MATERIAL_EQUAL 而非整图 EQUAL）。
2. **LockGraphDigest 改变是否传导到 PlanCoreDigest？** 是——G-C 两者均不同，且
   `lock_graph_digest` 是 plan payload 的组成部分。
3. **相同 semantic closure 下 PlanCoreDigest 是否可能不同？** 是——G-A/G-B closure 均为 2 个目标，
   但根文档 IR 不同，PlanCoreDigest 不同；“两 Plan 等价”的宣称必须基于完整 digest 比较，不能只看闭包。
4. **verify_locked_rebuild 如何处理？** G-A 对 G-B/G-C 的 rebuild 均失败（PlanCoreMismatch），
   无静默替换。
5. **Compiler cache key 是否含受影响身份？** 是——SemanticIrDigest 与 LockGraphDigest 均进入身份。
6. **SourceMap/UI/Worker/Region 是否仍排除？** 是——P15 九类排除对象继续由 SCV-007 可执行守卫。
7. **当前 P3 是否存在依赖图身份不一致风险？** 公开管线下无（universe 已去重）；
   LockGraph 保留 PRESERVE 语义对绕过 universe 的未来输入是潜在缺口，由对齐补丁记录。
8. **NORMALIZE 是否影响未提交内部 Plan 的 digest？** 公开路径下精确重复不改变边材料；
   结构不同的文档本就应有不同 digest，无静默替换。
9. **是否有冻结 Golden 依赖旧摘要？** 无 Runtime Wire Golden（P2 仍 draft_blocked）；
   冻结 corpus 本轮零修改。
10. **是否需要未来 Compatibility Edge？** 是——任何真实 digest 切换都需版本化兼容边，
    禁止在同一 Semantic Version 下静默替换身份算法（ND-01 约束保留）。

## 4. 证据类别隔离（ACV-007）

- `SIMULATED_CLOSURE_IDENTITY`：P15/P16 模拟器分帧普通 SHA-256，仅用于性质证明；
- `ACTUAL_LOCK_GRAPH_DIGEST` / `ACTUAL_PLAN_CORE_DIGEST`：仅由 af-compiler 集成测试观察，
  不写入 spec 侧 draft，不生成 hex golden。
- 投影只保存关系 token（BASELINE/EQUAL/EDGE_MATERIAL_EQUAL/DIFFERENT），不保存被测实现的输出 hex。

## 5. 未应用的对齐补丁

`PROPOSED_COMPILER_ALIGNMENT_PATCH`：目标 `LockGraph::build`，建议在排序后显式去重同身份边并加
冲突前置；当前公开管线无可观察变化，但闭合潜在缺口。`applied=false` 由 ACV-006 持续守卫，
批准前不得应用。
