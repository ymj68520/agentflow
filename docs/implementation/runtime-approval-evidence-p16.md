# P16 Approval Evidence 更新

> **文档编号**：AF-APPROVAL-EVIDENCE-P16@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-contract-alignment/contract-alignment.draft.json`
> **性质**：P15 审批包的 P16 证据更新；无 RATIFIED、无编号分配、无 Registry 修改。

## 1. AP-01 拆分更新

| 项 | P15 状态 | P16 证据 | 仍未批准 |
|---|---|---|---|
| ND-01/C-B | DIRECTION_AUTHORIZED | 五字段合同保持；与 NORMALIZE 的引用一致性由 CC-01..03 检查 | field_no、exact wire bytes |
| ND-02 | ON_HOLD → **NORMALIZE DIRECTION_AUTHORIZED** | Edge Identity 8 组件（4 INCLUDED/EXCLUDED、4 UNDECIDED）、冲突前置、五项性质、真实 G-A/G-B/G-C digest 证据、未应用对齐补丁 | 政策 RATIFIED、edge record 编号、UNDECIDED 组件来源、补丁应用 |

关键：AP-01 整体推进不等于 ND-02 已批准；`check_p16_direction("ND-02", true)` 仍返回 ACV-002。

## 2. AP-02 拆分更新

| 项 | P16 证据 | 仍未批准 |
|---|---|---|
| ND-03/C-B | 双类型权威矩阵保持，15 字段零增删 | 两 record 的 field_no、P5 struct 提升 |
| ND-11/C-A | **THREE_SCOPES_SEPARATED DIRECTION_AUTHORIZED**；VersionBinding 七字段、Allowed 兼容检查、R1-R10 可执行 | 三层 wire location、正式兼容矩阵注册、Upcaster Registry |

## 3. AP-03..06 阻断保持

- **AP-03**：ND-06 完成 DeliveryId 边界修订（ACV-013 可执行），但 ND-03 硬依赖未满足，
  正式完成仍阻断；ND-10 保持 OPEN。
- **AP-04（ND-09）**：仍等待 ND-04 payload schema，阻断不变。
- **AP-05（ND-04/05/07/08）**：缺源状态不变，P15 缺源清单保留。
- **AP-06（ND-12）**：七条 prose mapping 仍 `wire_alias_authorized=false`，外部 gate 不变。

## 4. 跨合同检查（CC-01..12）

11 项 PASS，1 项（CC-04 family version 与 run/epoch baseline 绑定）显式
`BLOCKED_MISSING_MACHINE_CONTRACT`——缺少未批准 AFIDL 时返回类型化阻断，不创造机器类型。

## 5. 下一轮最小人工裁定输入

1. ND-02 NORMALIZE 的正式 RATIFIED 与 edge record 编号授权；
2. ND-11 三层 wire location 与兼容矩阵注册方式；
3. 四项 UNDECIDED Edge Identity 组件的规范来源；
4. `PROPOSED_COMPILER_ALIGNMENT_PATCH` 是否应用（含版本化兼容边）；
5. ND-06 派生规则在 ND-03 闭包后的正式裁定；
6. ND-04/05/07/08 的 Normative Source 补充。

每项在机器投影中带选项、证据、风险与批准后允许的实施动作；本轮不自动进入 P17。
