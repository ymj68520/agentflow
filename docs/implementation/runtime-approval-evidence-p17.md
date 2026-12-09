# P17 Approval Evidence 更新

> **文档编号**：AF-APPROVAL-EVIDENCE-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/approval-evidence-p17.draft.json`
> **性质**：P16 审批包的 P17 证据更新；不修改 P16 历史投影；无 RATIFIED、无编号分配、无 Registry 修改。

## 1. AP-01 — ND-02 NORMALIZE

- 方向授权保持 DESIGN_DIRECTION_AUTHORIZED；`check_p16_direction("ND-02", true)` 仍被 ACV-002 拒绝。
- 真实入口审计完成（E1-E10）：精确重复边对 `LockGraph::build` 为 STRUCTURALLY_UNREACHABLE，
  去重 chokepoint 是 `SubflowIrUniverse::insert`；D1-D10 全部由真实构造器测试钉住。
- Edge Identity：4 个 P16 未决组件中 `source_declaration` 升级为证据性排除（限 edge record），
  其余 3 个 BLOCKED_MISSING_SOURCE，`edge_identity_complete()` 恒 false。
- 补丁评估：**PATCH_PARTIAL**（AC1/AC5/AC7 未满足），`applied=false` 由 LEV-006 守卫；
  隔离 digest 因果性未验证（ISOLATED_DIGEST_CAUSALITY_UNVERIFIED）。
- RATIFIED 前仍缺：3 项组件规范来源、edge record AFIDL 编号、兼容边、隔离因果测定。

## 2. AP-02 — ND-11 三层版本

- THREE_SCOPES_SEPARATED 方向保持；V-A/V-B/V-C 三候选各完成 13 属性机器对比，全部
  WIRE_LOCATION_UNDECIDED；15 字段信封守卫可执行（LEV-007），无第十六字段绕行。
- Run/Epoch 内部绑定、Migration/Takeover 不变量与 R1-R10 恢复表达到 MODEL_VERIFIED 水平。
- 仍缺：正式 wire location 裁定、RunManifest/EpochManifest AFIDL（CC17-05 类型化阻断）、
  注册兼容矩阵、Upcaster Registry（TODO-ARTIFACT-006）；不具备 AFIDL_NUMBERING 前置。

## 3. AP-03 — ND-06 EventKey

- DeliveryId 等物理字段排除在 P16 已完成；P17 追加 `owner_generation` 排除（LEV-014），
  九条幂等不变量可执行；EventKey 与 DedupeDigest 合同分离明确。
- 逻辑六字段的最终派生参与仍未冻结；ND-03 未闭包则 ND-06 不能 RATIFIED；ND-10 保持 OPEN。

## 4. AP-04 / AP-05 / AP-06 阻断维持

- **AP-04（ND-09）**：等待 ND-04 payload schema，阻断不变。
- **AP-05（ND-04/05/07/08）**：P17 未定位到新规范来源，缺源清单保留。
- **AP-06（ND-12）**：七条 prose mapping 仍 `wire_alias_authorized=false`，NAMING-1 外部 gate 不变。

## 5. 跨合同与发布门

CC17-01..16：15 PASS + 1 BLOCKED_MISSING_MACHINE_CONTRACT（CC17-05）。
`RATIFIED_DECISIONS=0`、`MACHINE_REGISTERED=0`、`FIELD_CLOSED=0`、
`CONFORMANCE_FROZEN=0`、`RELEASE_READINESS=RELEASE_BLOCKED`，P3 publishable 三 blocker 原样。
每项在机器投影中带选项、证据、风险与批准后允许动作；本轮不自动进入 P18。
