# ND-02 Duplicate Edge Policy Review — `ND-02-DUPLICATE-EDGE-DECISION-RECORD` (P15)

> **文档编号**：AF-LOCKGRAPH-DUP-P15@1
> **日期**：2026-11-05
> **机器投影**：`docs/implementation/drafts/runtime-schema-closure/duplicate-edge-policy.draft.json`
> **授权状态**：AUTH-HOLD-02（ON_HOLD，未批准）；P3 行为未修改。

## 1. P3 现状（源码审计，非推断）

- `LockGraph::build`（`af-compiler/src/lockgraph.rs`）：依赖按 target digest key 排序，
  **不去重**——重复依赖以多重性进入 lock-graph payload（PRESERVE）。
- PlanCore 闭包（`af-compiler/src/plan.rs`）：BFS 收集后 `sort + dedup_by`（NORMALIZE）。
- 两处在同一工作区对“重复”给出不同处理；P15 用独立模拟器量化差异，但不修改任何 P3 代码。

## 2. 三策略定义与模拟器

| 策略 | 重复依赖处理 | G2（`t-root: [d-a,d-a,d-b]`）结果 |
|---|---|---|
| REJECT | 重复即非法 | `REJECTED_DUPLICATE_EDGE`，无 identity |
| NORMALIZE | 排序后去重 | MATERIALIZED，t-root 依赖数 2 |
| PRESERVE | 排序保留重复（当前 LockGraph） | MATERIALIZED，t-root 依赖数 3 |

材料化规则（Python/Rust 各自独立实现，同规则不同代码）：u64 BE 长度前缀分帧，
`af-sim/lock-graph@1` tag + edge 数 + 逐 target/dep 分帧，普通 SHA-256 hex。
明确**不是** HashV1 domain digest；朴素拼接被排除（P14 CE-06 碰撞证据）。
PlanCore 闭包模拟：全部节点排序去重后 `af-sim/plan-closure@1` 分帧。

## 3. 十维影响（完整矩阵见投影 `impact_matrix`）

关键结论：

1. **LockGraph Identity**：NORMALIZE 与 PRESERVE 在 G2 上 identity_hex 不同（实测分歧 demo）。
2. **PlanCore Identity**：闭包去重使两策略下 plan closure identity **相同**——即同一语义闭包
   可对应不同 LockGraphDigest，存在“错误宣称两个 Plan 等价”与 compiler cache key 不一致风险。
3. **Rebuild Determinism**：PRESERVE 的确定性依赖输入顺序本身确定；REJECT 为确定性失败。
4. **Conflict Detection**：同 target 重复声明（冲突记录）在三策略下均为
   `REJECTED_CONFLICTING_RECORDS`，先于去重判定。
5. **Future Runtime Replay**：PRESERVE 要求 replay 精确重现多重性；REJECT 会拒绝历史重复输入。

## 4. Edge Identity 前置（八类，投影 `edge_identity_taxonomy`）

完全重复边与同内容不同顺序当前可判同身份；同 target 不同 digest/约束、不同来源记录、
冲突声明、自依赖、环均判不同身份，但 edge record 的正式机器定义（field_no、约束词汇、
provenance 字段、冲突诊断码）缺失——这是政策裁定前必须记录的精确阻断。

## 5. Fixture 覆盖（独立 Python expected，实验 B 共 24 case）

G1 空图、G2 完全重复、G3/G3' 同 target 不同 digest 对照、G5 重排同集合（identity 不变）、
G6 自依赖、G7 两节点环（三策略均 REJECTED_CYCLE）、冲突记录 fixture。

## 6. 推荐与所需批准（不自动生效）

- **推荐 NORMALIZE**：与 PlanCore 闭包现有去重一致，消除 LockGraph/PlanCore 身份分歧，
  且不引入“重复即非法”的历史输入兼容风险；规范来源依据为 v6 §24.2 的确定性闭包语义与
  P3 PlanCore 已实现行为。
- 推荐**不是** RATIFIED：需要用户对 ND-02 的正式裁定；批准后允许修改的代码范围限定为
  `af-compiler/src/lockgraph.rs` 的依赖归一化路径与对应诊断码，且必须先完成 edge record
  编号，再重算 exact bytes 与独立复核。
- REJECT 仍是可选替代（更强的输入合法性），PRESERVE 为维持现状选项。

## 7. 一致性风险实证（任务 §6.4）

`lockgraph_plancore_divergence_demo()`：G2 上 `lock_identities_differ=true`、
plan closure identity 政策不变、REJECT verdict=`REJECTED_DUPLICATE_EDGE`、
normalized 计数 `[0,0,2]` vs preserved `[0,0,3]`。该差异在 P15 被显式记录（SCV-004 守卫要求
分歧必须可见），而非被静默“修复”。
