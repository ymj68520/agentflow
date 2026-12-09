# Incident / Recovery / Failure 分层加固（P19）

> **文档编号**：AF-INCIDENT-HARDENING-P19@1
> **日期**：2026-11-06
> **机器投影**：`incident-boundary.draft.json`
> **真实测试**：`incident_classification.rs`（7 测试）、`audit_hardening.rs`；oracle INC-01..05
> **纪律**：Incident 不制造业务 Failure、不进 Reducer；UNKNOWN 不被审计路径改写。

## 1. 六平面回归（任务 §12.1）

P18 六平面（SemanticFailure / ControlTermination / RecoveryState / OperationalCondition /
RuntimeProtocolIncident / PlatformDegradation）全部保持；`IncidentRecord::detect` 仍立即
OPERATIONAL_GATE_HALTED，且没有任何 journal/reducer 写入 API。

加固断言：

- Audit Integrity Failure（AuditIntegrityIncident）生成独立 Incident Evidence，不自动生成 Workflow FailureValue；
- Incident 不被 HANDLE 捕获、不消耗业务 Retry、不修改 Reducer（AUV-017/AHV-019 守卫）；
- RecoveryBlocked 仍是非终态 Recovery State；WaitingQuota/RecorderUnavailable 仍是 Operational Condition，
  RecorderUnavailable 与 PolicyDenied 错误类别分离（AUV-011 vs AUV-012）；
- Owner Takeover 不自动清除 Incident；Audit Repair 成功不解除未解决 Security Incident（incident disposition 独立推进）。

## 2. UNKNOWN 集成（任务 §12.2）

使用真实 P8 类型 `ObservedReality::StillUnknown`（cross_plane 测试引用）：
`STILL_UNKNOWN → NOT_APPLIED` 在以下任一情形都被禁止——audit repair 成功、ACK 重试、incident resolution、owner takeover。
机制上：repair 门要求权威证据（AHV-016），动作机 UNKNOWN 状态 `retry_forbidden`（AHV-009），
两条路径都没有把未知结果改写为确定否定的能力。

## 3. Cause Evidence 三级（任务 §12.3）

| 级别 | Token | 达到条件 |
|---|---|---|
| 观察 | INCIDENT_OBSERVED | 证据不足时的 detect 结果 |
| 根因未验证 | INCIDENT_CAUSE_UNVERIFIED | 证据充分但未通过权威解析（默认） |
| 根因已验证 | INCIDENT_CAUSE_VERIFIED | `verify_cause` 出示 authority-sufficient verdict |

仅凭格式合法的 EvidenceDigest 不能确认根因——这与 resolver 的“自洽 ≠ 权威”原则一致（AHV-003/016）。

## 4. 故障矩阵新增点（任务 §14，P19-F01..F16）

与 Incident 直接相关的行：F14（incident cause 证据不足 → INCIDENT_CAUSE_UNVERIFIED，禁止合成 workflow failure）、
F06/F07（动作 UNKNOWN 与重复投递阻断）、F08（takeover 保持 UNKNOWN）。每行 11 属性，含 test_reference 与 oracle_reference 双映射，
全部确定性注入、无外部 Provider/Shell/Credential。
