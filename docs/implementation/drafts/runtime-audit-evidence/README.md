# Runtime Audit / Incident / Security Evidence Drafts (P18)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-06
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 编号、RATIFIED 决策、Runtime Golden 或注册 digest domain。
> 审计完整性使用内部 `INTERNAL_AUDIT_SHA256_DRAFT`（长度前缀分帧普通 SHA-256），与 14 个正式 HashV1 domain 类型隔离。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `evidence-inventory.draft.json` | `agentflow.internal.audit-evidence-inventory/1-draft`；`spec-check audit-evidence export evidence-inventory` | Primary Security Evidence 来源清单（12 属性），RunAdmissionRecord 唯一 MISSING_PRIMARY_EVIDENCE_SOURCE，0 个 durable-verified 声称 |
| `audit-stream.draft.json` | `agentflow.internal.audit-stream/1-draft`；`… export audit-stream` | Stream 分区、per-stream AuditSeq、十条 append 规则、幂等语义；无全局 audit total order |
| `integrity-chain.draft.json` | `agentflow.internal.audit-integrity-chain/1-draft`；`… export integrity-chain` | 分帧/链规则、四级验证层级、六类篡改检测、UNVERIFIED_WITHOUT_TRUSTED_ANCHOR 边界 |
| `segment-seal.draft.json` | `agentflow.internal.audit-segment-seal/1-draft`；`… export segment-seal` | Merkle draft 算法（奇数叶提升、空段根）、SIGNATURE_NOT_IMPLEMENTED、EXTERNAL_ANCHOR_NOT_AVAILABLE、TEST_ONLY_TRUST_ANCHOR |
| `recorder-gates.draft.json` | `agentflow.internal.audit-recorder-gates/1-draft`；`… export recorder-gates` | 两条写路径（primary_evidence_sufficient / pre_action_durable）、UNAVAILABLE≠DENIED、崩溃点、TEST_ONLY durable witness |
| `incident-taxonomy.draft.json` | `agentflow.internal.incident-taxonomy/1-draft`；`… export incident-taxonomy` | 六平面分离、10 个内部 incident kind、OperationalGateHalted 流程、四视图 projection |
| `repair-retention.draft.json` | `agentflow.internal.audit-repair-retention/1-draft`；`… export repair-retention` | 修复/纠正/Legal Hold 规则与 18 行确定性故障矩阵 F01-F18 |
| `approval-readiness.draft.json` | `agentflow.internal.audit-approval-readiness/1-draft`；`… export approval-readiness` | 允许/禁止的成熟度声称、DURABLE_AUDIT_NOT_VERIFIED、RELEASE_BLOCKED、禁止权威方向 |
| `audit-integrity-oracle.json` | `agentflow.internal.audit-integrity-oracle/1-draft`；**独立 Python** `tools/audit-integrity-oracle.py`（stdlib） | 44 case（实验 A-G），freeze_eligibility 全 BLOCKED |

## 纪律

1. Audit 不是第二份 Workflow Journal，不成为 Reducer 输入，不替代 PolicyDecision/DelegationGrant/ObligationEvidence/EffectGrant
   （AUV-001/002/016/017 与四条 FORBIDDEN_DIRECTIONS 可执行）。
2. 审计链只提供内部一致性；无可信 head/seal/anchor 时不宣称 TAMPER_PROOF 或 ALL_DELETIONS_DETECTABLE
   （AUV-008）；整链重写风险在 `integrity-chain` 投影显式标注。
3. Recorder 不可用时高权限动作 fail closed operationally（AUV-011，protected_action_count=0），
   与 policy denial（AUV-012）严格区分；pre_action_durable 生产资格保持 BLOCKED。
4. Repair 只从可验证 Primary Evidence 追加，不回写历史 seq、不批准曾被拒绝的 action；
   Correction 是新追加记录；Legal Hold 是独立 authority object，索引重建不解除。
5. Incident 不属于业务 FailureValue、不被 HANDLE 捕获、不合成 journal fact、不驱动 Reducer；
   六平面（SemanticFailure/ControlTermination/RecoveryState/OperationalCondition/RuntimeProtocolIncident/PlatformDegradation）严格分离。
6. P14–P17 全部既有投影字节不变（十门禁持续校验）；无新增 Journal Event（22）/Command（11）/Opcode（13）/Decision（5）/digest domain（14）。
