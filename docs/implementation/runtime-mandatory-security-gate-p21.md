# P21 强制安全门禁（Mandatory Security Gate）

> **文档编号**：AF-MANDATORY-GATE-P21@1
> **日期**：2026-11-06
> **机器投影**：`entry-surfaces.draft.json`、`admission-protocol.draft.json`
> **真实测试**：`tests/mandatory_gate.rs`（7）、release probe（14 错误）、oracle A/D 组
> **纪律**：INV-P21-01——任何 release 可达的受保护动作启动必须经过唯一强制准入边界。

## 1. 入口审计（任务 §3）

`entry_surface_inventory()` 记录 16 个权限敏感入口 × 12 属性，六种处置分类：
`AUTHORIZED_ENTRY / READ_ONLY_DIAGNOSTIC / LEGACY_NON_AUTHORIZING / TEST_ONLY /
INTERNAL_TRANSITION / UNVERIFIED`（UNVERIFIED 在 release 清单中为零，validator 强制）。

两个真实旁路确认并关闭：

| 旧入口（P20 及以前） | 旁路性质 | P21 处置 |
|---|---|---|
| `ProtectedActionMachine::request_start` | 布尔 gate 即可推进 start_counter | 删除；`request_start_with_permit` 需密封 permit |
| `AuditRecorder::pre_action_durable` | 无 permit 即可增加 protected_action_count | 重命名 `pre_action_durable_permitted`，permit action 不匹配先于计数拒绝 |
| `DualGateVerdict::evaluate_gates` | 布尔判断可被误当授权 | 保留为纯诊断；类型系统阻止其替代 permit（probe E0308） |
| `IncidentRecord::verify_cause(verdict)` | 通用 verdict 可确认根因 | 恒返回 MGV-016；仅 `verify_cause_bound` 可成功 |

## 2. 唯一准入边界

```text
ActionBoundAuthorityProof（P20，revalidate）
  + AuditCommitWitness（durable 路径，verify）
  + PreCommitActionBinding（P21，完整性）
        ▼ MandatoryActionGate::admit（单个 &mut 边界）
ProofUseRegistry 登记 + ActionTransitionStore CAS（同一突变内）
        ▼
密封 ActionAdmissionPermit（START_AUTHORIZED track 已提交）
        ▼ request_start_with_permit / consume_permit_for_start
ProtectedActionMachine 生命周期转移
```

`MandatoryActionGate::admit` 是 permit 的唯一构造路径；permit 14 个私有字段，
release 字面量构造与字段写入均被 E0616 拒绝。validator 断言全工作区恰好一个 permit 源。

## 3. Permit 规则（任务 §9）

- 跨 action/intent/run/epoch/scope/revision/fence：`require_binding` 返回 MGV-004；
- 重复消费：transition record 记录 permit_id，二次 `consume_permit_for_start` 返回 MGV-005；
- 无 TTL 发明：revision/fence/policy 变化驱动失效；safety overlay 缺源保持显式 BLOCKED；
- permit 不签发 grant、不成为 journal fact、不驱动 reducer；
- permit 与 witness 类型不可互换（密封类型，无 trait 通用转换）。

## 4. 零计数保证

policy deny（MGV-002）、UNKNOWN track（MGV-012）、stale fence（MGV-011）、
witness 不匹配（MGV-007/008）全部在任何 CAS 写入前拒绝，`admitted_count` 保持 0；
recorder 的 count 递增仅在 permit action 匹配且 append 成功后发生。

## 5. MGV-001..021 词汇

21 个稳定码覆盖：legacy 旁路（001）、未授权准入（002）、permit 伪造/跨用/双消费（003-005）、
预提交绑定（006-008）、状态不一致（009-010）、fence/UNKNOWN/ACK 误判（011-013）、
不可信恢复（014）、legacy correction/incident/hold（015-017）、生产冒充（018-019）、
成熟度与发布门（020-021）。
