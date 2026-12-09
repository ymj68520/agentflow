# Runtime Schema Closure Drafts (P15)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-05
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 编号、正式裁定或 Runtime Golden。
> P15 仅有 **DESIGN_DIRECTION_AUTHORIZED**（三项），它不是 RATIFIED、不是 AFIDL_NUMBERING_APPROVED、
> 不是 GOLDEN_FREEZE_APPROVED。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `plan-candidate-schema.draft.json` | `agentflow.internal.plan-candidate-schema/1-draft`；`spec-check schema-closure export plan` | ND-01/C-B 五字段候选 record（每字段 14 项合同属性）、九类排除对象、无 field_no、无 exact wire 声明 |
| `duplicate-edge-policy.draft.json` | `agentflow.internal.duplicate-edge-policy/1-draft`；`… export duplicate-edge` | 7 fixture + 冲突输入 × REJECT/NORMALIZE/PRESERVE 模拟器结果、十维影响矩阵、八类 edge identity、LockGraph/PlanCore 分歧实证（ND-02 ON_HOLD） |
| `envelope-dual-type.draft.json` | `agentflow.internal.envelope-dual-type/1-draft`；`… export envelope` | 15 字段 candidate/committed 放置矩阵、四列权威归属、6 项禁止字段（含 writer fence）、10 双向负例及稳定 SCV 码 |
| `version-scope.draft.json` | `agentflow.internal.version-scope/1-draft`；`… export version` | Envelope/PayloadType/Family 三层作用域对比、五值解析候选、七条 replay 规则、draft token 禁升规则 |
| `approval-packets-p15.draft.json` | `agentflow.internal.approval-packets-p15/1-draft`；`… export packets` | P14 六包的 P15 拆分（9 item），方向授权与 ON_HOLD/BLOCKED 边界机器化，ratified_items=0 |
| `schema-closure-oracle.json` | `agentflow.internal.schema-closure-oracle/1-draft`；**独立 Python** `tools/schema-closure-oracle.py`（stdlib only） | 53 case（实验 A-E）：ACE1 原语、重复边策略、envelope 权威、版本解析、EventKey；全部 freeze_eligibility=BLOCKED |

## 纪律

1. 模拟器 identity 是长度前缀分帧材料上的**普通 SHA-256**，显式标注不是 HashV1 domain digest；
   朴素字符串拼接不用于任何材料边界。
2. Rust 侧只**消费** Python 期望并独立重算（`run_schema_closure_oracle`）；伪造 Rust 生成器、
   删除 marker、GOLDEN_FROZEN 冒充均被 SCV-011/SCV-007 拒绝。
3. P14 的 `runtime-decision-review/**` 四份投影保持字节不变（由 decision-review 门禁持续校验）；
   P15 只新增文件，不创建第二套 Decision Registry 或 Canonical Encoder（ACE1 实验复用
   P13 `encode_experimental`）。
4. `spec-check schema-closure` 要求 0 SCV、53/53 oracle 通过、五投影字节同步、
   P10 聚合 RELEASE_BLOCKED、MACHINE_REGISTERED=0、FIELD_CLOSED=0。
5. P3 `LockGraph::build` 与 `PlanCore` 重复边语义在 ND-02 裁定前保持原样；模拟器只观察不修改。
