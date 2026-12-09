# ND-02 LockGraph NORMALIZE 语义定义（P16）

> **文档编号**：AF-LOCKGRAPH-NORM-P16@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-contract-alignment/duplicate-normalization.draft.json`
> **授权**：AUTH-DIRECTION-P16-01（NORMALIZE，DESIGN_DIRECTION_AUTHORIZED，非 RATIFIED）

## 1. Edge Identity 组成（任务 §4.2）

| 组件 | 参与 | 依据/阻断 |
|---|---|---|
| dependency_target_identity | INCLUDED | `DigestRefValue`(algorithm/domain/hex) 键，LockGraph::build 现行实现 |
| pinned_dependency_version/digest | INCLUDED | 精确 pin；不同 digest 即不同边（G3/G3' 实证） |
| source_component/package_identity | EXCLUDED | v6 §24.2 resolver 身份基于 target/dependency，无边级 package 字段 |
| provenance | EXCLUDED | 同源不同来源记录共享身份（P15 分类保留） |
| dependency_kind | UNDECIDED | 无机器化依赖类别词汇 |
| resolution_constraints | UNDECIDED | resolver-semantics@1 约束未在本仓库物化 |
| semantic_qualifiers | UNDECIDED | 限定词词汇缺失，禁止默认补全 |
| source_declaration | UNDECIDED | 声明位点不是当前 edge record 的一部分 |

四项 UNDECIDED 使 `edge_identity_complete()` 恒 false——正式 Edge Identity 闭包仍阻断，
NORMALIZE 仅在已定义部分（target + pinned digest）上成立，不声称完整规范闭包（ACV-003 守卫）。

## 2. 四类关系（任务 §4.3）

- **Identical Duplicate**：同 target 且依赖集合完全相同 → 允许 NORMALIZE；
- **Compatible Distinct**：不同 target 的兼容声明 → 无自动合并；
- **Conflicting**：同 target 不同依赖（版本/digest/约束冲突）→ `REFUSED_CONFLICTING`，
  禁止覆盖、保留第一条或选 latest；
- **Invalid Graph**：自依赖、环、缺 pin、非法 resolution → `REFUSED_INVALID_GRAPH`。

## 3. NORMALIZE 前置与可执行性质（任务 §4.4）

`normalize_edges` 先执行冲突/非法检测，再按 target 收敛、排序去重。独立 Python 参考实现
（`tools/contract-alignment-oracle.py`，NORM-01..08）与 Rust 双向对齐，性质：

- 幂等 `N(N(E)) = N(E)`：`normalize_is_idempotent`；
- 置换不变 `N(Perm(E)) = N(E)`：`normalize_is_permutation_invariant`（NORM-02）；
- 多重性无关 `N(E + identical(E)) = N(E)`：`normalize_ignores_multiplicity`（NORM-08）；
- 冲突不可掩盖：`conflicts_are_never_masked`（NORM-04/05/06）；
- 非同身份不合并：`non_identical_same_target_is_refused`（NORM-04 → ACV-004/005）。

简单 `sort + dedup()` 不等于合法规范归一化：冲突前置与身份前提缺一即拒绝。

## 4. 与 P3 现状的关系（审计结论）

- `SubflowIrUniverse::insert`（af-ir）在边进入快照前已 `sort + dedup` 精确重复 CALL_SUBFLOW；
- `LockGraph::build` 本身只排序不去重——其 PRESERVE 行为在当前公开管线下不可达（上游已归一化），
  但对绕过 universe 的未来输入仍是潜在缺口；
- PlanCore 闭包 BFS 后 `sort + dedup_by`（plan.rs），与 NORMALIZE 方向一致。

## 5. 推荐与所需批准（不自动生效）

推荐 NORMALIZE：与 PlanCore 现状一致、消除 LockGraph/PlanCore 身份分歧、不引入历史输入
兼容风险。正式落地前置：① edge record AFIDL field_no；② 四项 UNDECIDED 组件的规范来源；
③ 独立 NORMALIZE 裁定。`PROPOSED_COMPILER_ALIGNMENT_PATCH`（applied=false）列出目标函数、
影响 digest、受影响测试与兼容影响，仅作审查材料，P16 不修改任何 P3 生产算法。
