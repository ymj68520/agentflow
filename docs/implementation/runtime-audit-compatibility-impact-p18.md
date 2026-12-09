# Audit Plane 兼容性影响与跨模块集成（P18）

> **文档编号**：AF-AUDIT-COMPAT-P18@1
> **日期**：2026-11-06
> **机器投影**：`approval-readiness.draft.json`、`repair-retention.draft.json`
> **真实测试**：`af-audit-runtime/tests/cross_plane.rs`（5 测试）
> **纪律**：不新增 wire/ABI/domain；无 wire consumer、无 durable 历史，兼容性影响限于内部模型。

## 1. 八维兼容性分析（任务 §18 风格）

| 维度 | P18 影响 |
|---|---|
| Existing Internal Behavior | 新增独立 crate，不修改既有运行时行为；af-spec 仅新增只读校验与投影 |
| Public Reachable Behavior | 无公开 API 变化：AuditStream/Recorder 均为内部 INTERNAL/NON-WIRE 类型 |
| Test-only Behavior | 故障注入经 `fault_injection` 与 `records_mut_for_fault_injection`（`#[doc(hidden)]`）隔离 |
| Digest Identity | 仅新增 `INTERNAL_AUDIT_SHA256_DRAFT` 普通 SHA-256；14 个 HashV1 domain 零变化（AUV-007 守卫） |
| Replay Semantics | Audit 永不进入 Reducer（AUV-017），既有 replay 路径零改动 |
| Wire Encoding | 无 wire schema、无 AFIDL/ABI 编号；JournalEventEnvelope 仍 22 event/15 字段 |
| Historical Recovery | 无 durable audit 历史；模型证据上限 MODEL_VERIFIED/INVARIANT_VERIFIED |
| Future Compatibility Edge | 未来真实 digest 切换/anchor 接入需独立授权与版本化兼容边 |

## 2. 四条跨模块链路（任务 §14）

### 链路 A — 正常安全证据链
`EffectIntent → PolicyDecision → ObligationEvidence → EffectGrant → ProviderDispatchRecord →
EffectReceipt → Audit Projection → Integrity Verification`

集成测试 `link_a_normal_security_evidence_chain_projects_without_replacement`：
audit 仅以 `PrimaryEvidenceRef("EffectGrant", …)` 引用既有证据；crate 依赖图上 audit 无法签发 grant
（`reject_cross_plane_authority` AUV-002）。

### 链路 B — UNKNOWN / Reconciliation
P8 `ObservedReality::StillUnknown` 是独立 primary evidence；测试证明 audit repair 在缺少证据时
返回 AUV-013，**不能把 UNKNOWN 修复成 NOT_APPLIED**，也无权解除 RecoveryBlock；reconciliation 仍需原授权。

### 链路 C — Owner Takeover
使用真实 `af_durability::{RunIdentity, ExecutionEpoch, RunOwnerGeneration, JournalWriterFence}`：
generation 单调递增；takeover 前后 audit record digest 字节不变；AuditSeq 与 fencing 类型无转换路径；
新 owner 不能凭 audit record 获得 effect 权限（AUV-002）。

### 链路 D — Privileged Action
`pre_action_durable` 经 `PreActionRequest` 模型化 commit-before-action；recorder 离线时
`protected_action_count == 0`（AUV-011）；durable witness 显式 TEST_ONLY，不声明生产持久审计。

## 3. 成熟度纪律（任务 §23 最终纪律）

允许且测试支撑的声称：`AUDIT_MODEL_VERIFIED`、`AUDIT_INTEGRITY_INVARIANT_VERIFIED`、
`SECURITY_EVIDENCE_BOUNDARY_TESTED`、`REFERENCE_ORACLE_VERIFIED`（44/44 独立 oracle）。

明确禁止：`AUDIT_WIRE_FROZEN`、`DURABLE_AUDIT_VERIFIED`、`DISTRIBUTED_AUDIT_VERIFIED`、
`EXTERNAL_ANCHOR_VERIFIED`、`PRODUCTION_AUDIT_VERIFIED`——这些仅出现在 approval-readiness 投影的
禁止列表中；`DURABLE_AUDIT_NOT_VERIFIED` 是当前唯一 durable 状态词。

## 4. 对 P17 阻断的保持

P17 `PATCH_PARTIAL`、`WIRE_LOCATION_UNDECIDED`、CC17-05 BLOCKED、Edge Identity 三缺源、
`ISOLATED_DIGEST_CAUSALITY_UNVERIFIED` 均未被 P18 关闭（`checklist_62_p17_gates_remain_in_their_blocked_state`）；
对齐补丁仍 `applied=false`。
