# Runtime Contract Alignment Drafts (P16)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-06
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 编号、RATIFIED 决策或 Runtime Golden。
> P16 仅有两项 **DESIGN_DIRECTION_AUTHORIZED**（ND-02 NORMALIZE、ND-11 三层分离），均非 RATIFIED。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `duplicate-normalization.draft.json` | `agentflow.internal.duplicate-normalization/1-draft`；`spec-check contract-alignment export duplicate-normalization` | 8 组件 Edge Identity（含 UNDECIDED 阻断）、四类关系、NORMALIZE 前置与五项性质（幂等/置换/多重性/冲突不掩盖/非同身份不合并） |
| `digest-propagation.draft.json` | `agentflow.internal.digest-propagation/1-draft`；`… export digest-propagation` | G-A/G-B/G-C 真实 digest 关系期望（三类 evidence class 严格分离）、未应用的 `PROPOSED_COMPILER_ALIGNMENT_PATCH` |
| `event-key-boundary.draft.json` | `agentflow.internal.event-key-boundary/1-draft`；`… export event-key-boundary` | P16 修订：DeliveryId 等 6 项物理投递字段移出逻辑 EventKey；P15 投影保持字节不变并记录 revision diff |
| `replay-safety.draft.json` | `agentflow.internal.version-replay/1-draft`；`… export replay-safety` | 三层作用域、VersionBinding 七字段、R1-R10 replay 决策表、wire 位置未冻结声明 |
| `contract-alignment.draft.json` | `agentflow.internal.contract-alignment/1-draft`；`… export approval-evidence` | 两项 P16 方向授权、12 项跨合同检查（CC-04 显式 BLOCKED_MISSING_MACHINE_CONTRACT） |
| `contract-alignment-oracle.json` | `agentflow.internal.contract-alignment-oracle/1-draft`；**独立 Python** `tools/contract-alignment-oracle.py`（stdlib only） | 43 case（实验 A-F），freeze_eligibility 全 BLOCKED |

## 纪律

1. 真实 P3 digest 仅在 `af-compiler` 集成测试中观察；本目录不写任何 digest hex golden，
   模拟器 identity（普通 SHA-256 分帧）与 ACTUAL_*_DIGEST 由 ACV-007 严格隔离。
2. 关键实测结论（G-B）：精确重复 CALL_SUBFLOW 在 `SubflowIrUniverse::insert` 即被去重，
   真实根边依赖材料 G-A/G-B 相等（EDGE_MATERIAL_EQUAL），但文档 IR 结构不同导致整体
   LockGraphDigest/PlanCoreDigest 不同（DIFFERENT）——这是正确的内容寻址，不是归一化缺陷。
3. Rust 侧只**消费** Python 期望并独立重算（`run_contract_alignment_oracle`）；伪造 Rust
   生成器、删除 marker、GOLDEN_FROZEN 冒充均被 ACV-014 拒绝。
4. P14/P15 全部既有投影字节不变（八门禁持续校验）；无第二套 Decision Registry、
   Codec 或 Release Gate；ACE1 实验继续复用 P13 `encode_experimental`。
5. P3 生产身份算法（`LockGraph::build`、`plan_core_payload`）零修改；对齐补丁仅为审查材料
   （`applied=false`，ACV-006 守卫）。
