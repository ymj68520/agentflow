# P28 Repair / Correction / Pre-action 三路径统一审计（规范 §6）

> INTERNAL DRAFT。源码：`repair_transaction.rs`、`repair.rs`、`recorder.rs`、`stream.rs`。

## 1. Repair（R-A 模型）

`RepairTransactionLedger` 仍是事务状态所有者；受保护 append 发生在统一事务候选工作集内，`for_repair(proof_id, operation_id, stream_identity, revision)` 把 proof、操作、stream 绑定进许可。`Proof Consumption ⇔ Matching Repair Commit Fact` 仅在可信完整的 R-A 状态成立，TBV-015 阻断跨事务 proof 复用。

## 2. Correction

`issue_correction_authority` 仍要求 target stream/seq/evidence/revision 存在性；`append_correction_authorized` 使用 `for_correction(authority_id, operation, stream, revision)`，自供字符串无法获得许可。P19 `authorized:` 字符串仍只是格式辅助。

## 3. Pre-action Durable

`AuditRecorder::pre_action_durable_permitted` 在 append 前以 `for_pre_action(permit_id, action, stream, revision)` 签发许可；仅凭 permitId 字符串不能形成写资格。Pre-action audit 记录的提交不自动证明 ProtectedAction 已启动（七事实平面保证）。

## 4. General Audit Append（不回归项）

`PRIMARY_EVIDENCE_PROJECTION` 与普通 audit/seed 记录继续使用通用 `append`，无 permit 要求；安全分类只由闭合的 `ProtectedOperation` 合同决定。`legal_hold`/incident 路径测试全部保持。

## 5. 证据

`protected_permit`、`protected_identity_matrix`、`repair_identity`、`repair_retention`、`action_gate`、`recorder_gate` 全绿；P28-T19 记录 correction 权威残余风险（内存态）。
