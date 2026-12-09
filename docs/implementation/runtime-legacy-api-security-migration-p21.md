# P21 Legacy API 安全迁移记录

> **文档编号**：AF-LEGACY-MIGRATION-P21@1
> **日期**：2026-11-06
> **机器投影**：`legacy-migration.draft.json`（6 条迁移记录，含 test_evidence）
> **纪律**：安全要求优先于保留不安全旧接口；无兼容快捷方式留在 release 构建。

## 1. 迁移表（old_api / security_gap / new_api / behavior_difference）

| old_api | security_gap | new_api | behavior_difference / test_evidence |
|---|---|---|---|
| `request_start(identity, key, gates, seq)` | 无 permit 即可推进动作状态 | `request_start_with_permit(..., permit, context)` | 旧名 release 解析 E0599；conflation 由 AHV-008 收紧为 MGV-001，UNKNOWN 重试 AHV-009→MGV-012；action_machine.rs 全量迁移 |
| `pre_action_durable(req)` | counter 可无 permit 移动 | `pre_action_durable_permitted(req, permit)` | permit action 不匹配在 policy 检查前拒绝；recorder_gate.rs/cross_plane.rs 迁移 |
| `DualGateVerdict` 作为授权器 | 布尔值可被误为准入 | 仅诊断；授权归 MandatoryActionGate | 类型不匹配 E0308；dual_gates_remain_pure_diagnostics |
| `verify_cause(verdict)` | 通用 verdict 确认根因 | `bind_incident_cause` + `verify_cause_bound` | 旧路径恒 MGV-016；incident_classification/audit_hardening 迁移 |
| `place_hold/release_hold`（P19 credential） | 未绑定 hold/operation proof | 内部改为先 `issue_hold_operation` 再走 `*_hold_authorized` | 签名保留、强度等价；AUV-015 失败面不变；repair_retention 零改动通过 |
| `append_correction`（`authorized:` 字符串） | 字符串被当充分授权 | `issue_correction_authority` + `append_correction_authorized` | 旧方法保留为格式辅助（MGV-015 语义），不能授权动作；历史链不变 |

## 2. 语料兼容层（不静默改历史投影）

P19 `audit-hardening-oracle.json` 字节保持不变；af-spec runner 内显式映射
MGV→AHV（conflation→AHV-008、UNKNOWN→AHV-009 等），映射代码与 behavior difference
记录在 `runtime_audit_hardening.rs::run_action_case`，供审查而非隐藏。

## 3. 调用方迁移统计

- af-audit-runtime：action_machine（6 调用点）、recorder_gate（6）、cross_plane（1）、
  incident_classification（1）全部迁移；
- af-spec：两个 oracle runner 与两个集成测试迁移，新增 `runtime_p21_support` 私有夹具；
- P18/P19/P20 历史 oracle 计数（44/36/68）零变化，全部继续通过。

## 4. 未迁移即阻断的证据

release probe denied  crate 实测：`request_start` E0599、`pre_action_durable` E0599、
permit 字面量 E0616、布尔 gate 替代 permit E0308、permit 字段写入 E0616；
环境性错误（E0432 等）在 verify.sh 中显式拒收，隔离证据不依赖任意编译失败。
