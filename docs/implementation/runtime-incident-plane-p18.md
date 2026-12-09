# Runtime Incident 六平面分类与进度阻断（P18）

> **文档编号**：AF-INCIDENT-PLANE-P18@1
> **日期**：2026-11-06
> **机器投影**：`incident-taxonomy.draft.json`
> **真实测试**：`af-audit-runtime/tests/incident_classification.rs`（6 测试）
> **纪律**：Incident 不是 Workflow Failure，不被 HANDLE 捕获，不写 Journal、不改 Reducer。

## 1. 六类运行结果严格分离（任务 §13.1，v6 §22.12/§24.15）

| Plane | Token | 归属 |
|---|---|---|
| Semantic Failure | SEMANTIC_FAILURE | 业务 FailureValue（incident 永不进入） |
| Control Termination | CONTROL_TERMINATION | 结构化控制终止（incident 永不进入） |
| Recovery State | RECOVERY_STATE | 恢复生命周期（RecoveryBlocked 为非终态） |
| Operational Condition | OPERATIONAL_CONDITION | 配额/容量/部署（WaitingQuota、RecorderUnavailable、WorkerLost） |
| Runtime/Protocol Incident | RUNTIME_PROTOCOL_INCIDENT | 运行时/协议异常真相 |
| Platform Degradation | PLATFORM_DEGRADATION | 平台降级（StorageIncident 归此） |

无万能 `ErrorState`；`IncidentProjection` 保持 Outcome / Conditions / Incidents / Recovery Status 四个独立视图，
不合并为通用错误列表。

## 2. RuntimeIncidentKind（内部词汇，非注册 wire enum）

十个内部 kind：RuntimeInvariantViolation、JournalSemanticMismatch、ProtocolConflict、CommandConflict、
ArtifactIntegrityViolation、DurabilityInvariantViolation、SecurityGateFailure、CompatibilityIncident、
StorageIncident（plane=PLATFORM_DEGRADATION）、AuditIntegrityIncident。

v6 §24.15 六个名称逐字保留；Security/Compatibility/Storage/Audit 类异常按 §13.2 扩展，全部标注未编号。

## 3. 不可混淆边界（任务 §13.3，测试逐条覆盖）

- Incident 不是 FailureValue，不由 HANDLE 捕获；
- ProtocolConflict 不消耗业务 Retry；JournalSemanticMismatch 不生成伪造业务 Failed Event；
- RecoveryBlocked 是非终态 Recovery State；WaitingQuota 是 Operational Condition；
- RecorderUnavailable 是平台/运行条件（与 AUV-012 policy denial 分离）；
- WorkerLost 不自动成为业务 Failure；Unknown Effect 不自动允许 Retry；
- Platform Degradation 不直接意味着 Workflow Terminal。

## 4. 进度阻断路径（任务 §13.4）

`IncidentRecord::detect` 即将 disposition 置为 `OPERATIONAL_GATE_HALTED`：

```text
Incident Detected → Operational Progression Gate → Safe Halt / Investigation / Recovery
```

而非 Synthetic Workflow Failure 或 Reducer State Mutation。转换只更新 incident 自身 disposition
（UnderInvestigation/Recovering/Resolved），无 journal 写入 API；`reject_workflow_failure_synthesis`
（AUV-016）与 `reject_reducer_input_claim`（AUV-017）是可执行守卫。

## 5. Incident Evidence（任务 §13.5）

`IncidentEvidence { source, evidence_digest, sufficient }`：证据不足时 `sufficient=false` 保留不确定性，
不制造已确认 cause；digest 走内部 draft SHA-256，与 audit 链同类材料但独立用途。
Incident Wire Schema 缺失，正式机器状态对应关系留待后续裁定（报告 §R 阻断项）。
