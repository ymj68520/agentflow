# P20 双证明动作启动门禁（Action Start Gate）

> **文档编号**：AF-ACTION-GATE-P20@1
> **日期**：2026-11-06
> **机器投影**：`action-gate.draft.json`
> **真实测试**：`tests/action_gate.rs`（13）、oracle C 组（12）
> **纪律**：不新建第二套状态机；P19 `ProtectedActionMachine` 仍是唯一生命周期状态机，
> 本门禁只做准入判定。每条拒绝路径 `admitted_count` 保持为 0 并携带稳定诊断。

## 1. 双证明（任务 §6.1）

1. **ActionBoundAuthorityProof**——针对当前 context 重验通过（TOCTOU）；
2. **ApplicableAuditCommitWitness**——pre_action_durable 路径必须，且与 proof 绑定同一
   action/intent/run/epoch context。

## 2. 九项准入条件与诊断（任务 §6.2/§6.4）

| 条件 | 失败诊断 | 家族 |
|---|---|---|
| policy permit | AUV-012（授权失败，非可用性） | AUV |
| proof 存在 | PBV-001 | PBV |
| proof 重验（revision/fence/context） | PBV-003..007 | PBV |
| proof 单次消费登记 | PBV-003 | PBV |
| recorder 可用（durable 路径） | AUV-011（运行性 fail-closed） | AUV |
| witness 存在（durable 路径） | PBV-008 | PBV |
| witness 13 项核对 | PBV-006/009/010/011/013 | PBV |
| 非 UNKNOWN/reconciliation 状态 | PBV-014 | PBV |
| 重投递 intent 材料一致 | PBV-015 | PBV |

`GateRejection { code, family, reason }` 显式区分 AUV 与 PBV 家族，策略拒绝与
recorder 中断永远不混类。

## 3. 两条写路径（任务 §6.3）

- `primary_evidence_sufficient`：需要 action-bound proof，不需要 witness；
  recorder 不可用只影响后续审计投影，不阻断准入（与 P18/P19 语义一致）。
- `pre_action_durable`：proof + witness 双证明；`ExecutionEnvironment::Production`
  下 test witness 直接 PBV-013——第 5 级生产 durable 不可达，生产路径在 P20 全程阻断。

## 4. 零计数保证（任务 §6.4）

`ActionStartGate` 独立维护 `admitted_count`/`rejected_count`；全部 12 个 oracle C 组
负例与 13 个集成测试断言：拒绝路径计数为零，rejection 留存于 `rejections()` 供诊断。

## 5. 身份分离（INV 保持）

- Audit Append Identity（stream idempotency key）决定审计记录去重；
- Protected Action Identity（`action_id` + `delivery_id`）决定逻辑动作；
- 两者相等在 P19 即 AHV-008；P20 witness 同时绑定两者，跨动作复用即 PBV-010。

## 6. 与 P19 接口的关系（无破坏式变更）

P19 `DualGateVerdict::evaluate_gates` 与 `ProtectedActionMachine::request_start` 保留，
P19 测试零改动继续通过；P20 新增 `ActionStartGate::admit` 作为首选准入路径。
迁移清单见 `runtime-proof-compatibility-p20.md`。

## 7. 红投递与 UNKNOWN

- 同 action 新 delivery：registry 允许同 action 再出示 proof，动作机保证不二次 start；
- 同 action 不同 intent 材料：PBV-015；
- UNKNOWN / RECONCILIATION_REQUIRED：PBV-014，先独立对账，禁止盲重试（INV-P20-04）。
