# Runtime LockGraph / Version Preflight Drafts (P17)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-06
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 编号、RATIFIED 决策或 Runtime Golden。
> P17 不新增授权方向：ND-01/C-B、ND-02 NORMALIZE、ND-03/C-B、ND-11 三层分离仍仅为
> **DESIGN_DIRECTION_AUTHORIZED**，P16 对齐补丁保持 `applied=false`。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `entry-surfaces.draft.json` | `agentflow.internal.lockgraph-entry-audit/1-draft`；`spec-check lockgraph-version-preflight export entry-surfaces` | E1-E10 真实入口表面（12 属性）、D1-D10 直接输入发现、两条防御性 failure arm、Edge Identity 深审摘要 |
| `edge-identity.draft.json` | `agentflow.internal.edge-identity-audit/1-draft`；`… export edge-identity` | 四个 P16 未决组件的十属性深审：3 项 BLOCKED_MISSING_SOURCE，source_declaration 证据性排除（edge record 范围） |
| `patch-impact.draft.json` | `agentflow.internal.compiler-alignment-preflight/1-draft`；`… export patch-impact` | Current/Proposed 12 行差异矩阵、8 项准入条件（PATCH_PARTIAL）、ISOLATED_DIGEST_CAUSALITY_UNVERIFIED |
| `version-wire-binding.draft.json` | `agentflow.internal.version-wire-binding/1-draft`；`… export version-wire-binding` | V-A/V-B/V-C 三候选各 13 属性、15 字段信封守卫、WIRE_LOCATION_UNDECIDED |
| `baseline-replay.draft.json` | `agentflow.internal.baseline-replay/1-draft`；`… export baseline-replay` | Epoch 绑定、Migration/Takeover 不变量示例、R1-R10 恢复表、CC17-01..16（一项 BLOCKED_MISSING_MACHINE_CONTRACT） |
| `eventkey-review.draft.json` | `agentflow.internal.eventkey-review/1-draft`；`… export eventkey-review` | 6 逻辑字段、7 项物理/协调排除（含 owner_generation）、9 条幂等不变量、ND-10 OPEN |
| `approval-evidence-p17.draft.json` | `agentflow.internal.approval-evidence-p17/1-draft`；`… export approval-evidence` | AP-01..06 的 P17 证据更新与剩余阻断 |
| `lockgraph-preflight-oracle.json` | `agentflow.internal.lockgraph-preflight-oracle/1-draft`；**独立 Python** `tools/lockgraph-preflight-oracle.py`（stdlib only） | 55 case（实验 A-G），freeze_eligibility 全 BLOCKED |

## 纪律

1. 真实 P3 digest 仅在 `af-compiler` 集成测试（`tests/lockgraph_direct_input.rs`，D1-D10）中观察；
   本目录不写任何 digest hex golden；模拟材料与 ACTUAL 观察由 LEV-005 严格隔离。
2. 关键审计结论：精确重复边在 `SubflowIrUniverse::insert` 即被去重，`SubflowTarget` 无私有构造器，
   重复注入对 `LockGraph::build` 为 STRUCTURALLY_UNREACHABLE；自依赖/环因内容寻址不动点不可构造，
   实际命中 NotClosed，Cycle/MissingDependencies arm 为无可达构造器的纵深防御。
3. 补丁准入计算为 PATCH_PARTIAL（AC1/AC5/AC7 未满足）；`ISOLATED_DIGEST_CAUSALITY_UNVERIFIED`
   显式记录 G-A/G-B 根 IR 混杂因素，不宣称独立测定多重性对完整 digest 的因果影响。
4. JournalEventEnvelope 冻结为 15 字段；family_version/envelope_schema_version 作为第十六字段被
   LEV-007 拒绝；三层版本 wire location 全部 WIRE_LOCATION_UNDECIDED。
5. P14/P15/P16 全部既有投影字节不变（九门禁持续校验）；无第二套 Decision Registry、Codec、
   Release Gate 或 encoder；P3 生产身份算法零修改（git diff 仅测试文件与 af-spec 草案模块）。
