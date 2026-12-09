# P15 Approval Packet Updates

> **文档编号**：AF-APPROVAL-PACKETS-P15@1
> **日期**：2026-11-05
> **机器投影**：`docs/implementation/drafts/runtime-schema-closure/approval-packets-p15.draft.json`
> **性质**：P14 六包的拆分细化；P14 投影文件保持字节不变。无 RATIFIED、无编号分配。

## 1. 拆分总览（9 个 P15 item）

| Item | P14 包 | 决策 | 授权 | P15 状态 | 下一项人工决定 |
|---|---|---|---|---|---|
| P15-AP01-A | AP-01 | ND-01 | DIRECTION_AUTHORIZED | DIRECTION_AUTHORIZED | 裁定字段约束并授权 AFIDL 编号 |
| P15-AP01-B | AP-01 | ND-02 | ON_HOLD | ON_HOLD | 三策略选择（推荐 NORMALIZE，见 lockgraph 文档） |
| P15-AP02-A | AP-02 | ND-03 | DIRECTION_AUTHORIZED | DIRECTION_AUTHORIZED | 裁定权威矩阵并授权双 record 编号 |
| P15-AP02-B | AP-02 | ND-11 | DIRECTION_AUTHORIZED（作用域未批准） | DIRECTION_AUTHORIZED | 选择版本作用域，与 ND-03 联合审查 |
| P15-AP03-A | AP-03 | ND-06 | NOT_AUTHORIZED | BLOCKED_ON_DECISION | ND-03 闭包后再审 |
| P15-AP03-B | AP-03 | ND-10 | NOT_AUTHORIZED | BLOCKED_ON_DECISION | ND-06 后规范裁定 domain/前缀 |
| P15-AP04 | AP-04 | ND-09 | NOT_AUTHORIZED | BLOCKED_ON_DECISION | 等 ND-04 payload schema |
| P15-AP05 | AP-05 | ND-04/05/07/08 | NOT_AUTHORIZED | DEFERRED_MISSING_SOURCE | 补齐规范来源 |
| P15-AP06 | AP-06 | ND-12 | NOT_AUTHORIZED | EXTERNAL_GATE_REQUIRED | NORMATIVE_RETRIEVAL + COMPATIBILITY |

## 2. 纪律要点

- AP-01 整包在 P14 为 REVIEWABLE，但 P15 明确拆分：ND-01 方向已确认 ≠ ND-02 已批准；
  ND-02 保持 ON_HOLD，三策略模拟器证据只供下轮裁定。
- AP-02 两项方向授权不等于 Journal Schema 闭合：无 field_no、P5 struct 未提升为 AFIDL、
  版本作用域仍开放。
- AP-03/04/05/06 的阻断不因本轮方向授权间接解除；ND-10 保持 OPEN，14 domain 表不变。
- 每个 item 同时带 `reviewable_evidence` 与 `unapproved` 清单；`ratified_items=0`。

## 3. 下一轮最小人工裁定事项（任务 §14 审批输出）

1. **ND-02 Duplicate Edge Policy**：REJECT / NORMALIZE（推荐）/ PRESERVE，附模拟器与分歧证据；
2. **ND-11 Version Scope**：Envelope / PayloadType / Family 的作用域选择与兼容矩阵；
3. **ND-01 Candidate Field Constraints**：五字段合同是否具备正式裁定条件；
4. **ND-03 Authority Constraints**：双类型权威矩阵是否具备正式裁定条件；
5. **ND-06 EventKey**：是否可进入下一轮规范裁定（前置 ND-03 闭包）；
6. 仍须补充 Normative Source 的事项：ND-04 failure 词汇/MigrationApplied、ND-05 派生规则、
   ND-07/08 时间语义。

每项在机器投影中均带选项、推荐、证据、风险与批准后允许的实施动作。
