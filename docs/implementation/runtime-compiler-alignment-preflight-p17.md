# Compiler 对齐补丁应用前评估（P17）

> **文档编号**：AF-ALIGNMENT-PREFLIGHT-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/patch-impact.draft.json`
> **纪律**：复用 P16 `PROPOSED_COMPILER_ALIGNMENT_PATCH`，**不应用**；P3 生产身份算法零修改。

## 1. 三类变更严格区分（任务 §7.1）

- **SAFETY_PROTECTIVE**：只拒绝规范已认定非法、且当前生产路径不应接受的输入；合法输入的 digest/返回值不变。
- **IDENTITY_SEMANTIC**：改变合法输入的 canonical material 或 digest。
- **API_BEHAVIOR**：改变调用方可观察返回值、错误类别或接受输入集合。

`PATCH_IMPACT_MATRIX` 12 行（D1-D10 + G-A/G-B + G-C）逐行标注三类标签。所有 PUBLIC_REACHABLE 行均非
IDENTITY_SEMANTIC；D7/D8 的错误类别提前属于 API_BEHAVIOR，但输入本身 STRUCTURALLY_UNREACHABLE。

## 2. 八项准入条件（任务 §7.3）

| 条件 | 要求 | 状态 | 证据 |
|---|---|---|---|
| AC1 | Edge Identity 前置明确 | **不满足** | 3 组件 BLOCKED_MISSING_SOURCE |
| AC2 | 冲突规则有规范依据 | 满足 | v6 §24.2 + NORMALIZE 方向授权 |
| AC3 | 真实入口可达性已审计 | 满足 | E1-E10 表面表 |
| AC4 | 公开合法输入差异已分类 | 满足 | 12 行矩阵 |
| AC5 | 真实 digest 变化风险已分析 | **不满足** | ISOLATED_DIGEST_CAUSALITY_UNVERIFIED |
| AC6 | locked rebuild 行为已分析 | 满足 | D10 + P16 观察 |
| AC7 | 版本化兼容策略明确 | **不满足** | CompatibilityManifest AFIDL 不存在 |
| AC8 | P3 生产实现未被提前修改 | 满足 | git diff 仅测试/草案；applied=false |

机器计算结果：`assess_patch_admission() = PATCH_PARTIAL`（5/8 满足）。任何 applied 声称被 LEV-006 拒绝。

## 3. 隔离 digest 因果性（任务 §7.4）

P16 G-A/G-B 的根 IR 文档本身不同（单 leaf vs 双 leaf SEQUENCE），“相同完整根 IR、仅重复边多重性不同”
的输入在当前类型系统中不可构造（D3 STRUCTURALLY_UNREACHABLE）。因此：

- 不宣称已独立测定 NORMALIZE 对完整 P3 digest 的因果影响；
- 投影显式记录 `ISOLATED_DIGEST_CAUSALITY_UNVERIFIED`；
- 已知混杂因素（根 IR 身份）在矩阵 G-A/G-B 行保留。

## 4. 公开路径影响结论

1. 公开管线下精确重复边在 universe 插入期已去重，补丁的去重分支无可达输入，无合法 digest 变化；
2. 不同 pin（G-C）在当前与候选语义下都保留为不同身份；
3. 未应用补丁不削弱现有安全边界：NotClosed/Cycle/重复 pin 拒绝均在更上游生效；
4. 任何未来真实 digest 切换仍需版本化兼容边，禁止在同一 Semantic Version 下静默替换身份算法。
