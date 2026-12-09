# P27 Repair Ledger 所有权与直接写表面闭包（TBV-016..018）

> INTERNAL DRAFT。源码：`stream.rs`、`repair_transaction.rs`、`repair.rs`、`recorder.rs`。

## 1. General vs Repair-specific 区分（规范 §7.2）

`AuditStream::append` 仍是通用审计追加入口，但受保护类别集合
`PROTECTED_RECORD_CATEGORIES = [AUDIT_BACKFILL, AUDIT_CORRECTION, PRE_ACTION_DURABLE]`
被显式拒绝（TBV-018）：字符串标记不能再伪造授权 repair/correction/pre-action 历史。
`PRIMARY_EVIDENCE_PROJECTION` 等通用类别与测试用 `SEED/OTHER/T` 不受影响。

## 2. 密封写许可 `ProtectedAppendPermit`

- 私有字段，无外部字面量构造；crate 内 `for_repair`/`for_correction`/`for_pre_action` 三个构造器分别绑定 proof/correction authority/admission permit；
- 显式 `explicit(category, reference)` 供确定性测试与读模型投影，校验类别合法且引用非空；
- `append_protected` 校验 permit 类别与记录类别一致，类别错配返回 TBV-018，底层仍走 head CAS/幂等/敏感词规则。

## 3. 接线

| 写路径 | 类别 | permit 来源 |
|---|---|---|
| `RepairTransactionLedger::commit` | AUDIT_BACKFILL | `for_repair(proof_id)` |
| `append_correction_authorized` | AUDIT_CORRECTION | `for_correction(stream:seq:evidence)` |
| `AuditRecorder::pre_action_durable_permitted` | PRE_ACTION_DURABLE | `for_pre_action(permit_id)` |
| `AuditRecorder::record_projection` | PRIMARY_EVIDENCE_PROJECTION | 通用 append（不受限） |

## 4. 直接写表面的三个事实

1. `RepairProofUseRegistry::record_use` 仍 pub（单用途 SAV-011 语义保留），但只在 ledger 交换候选上调用，直接调用不产生 committed fact（TBV-017 由测试固定）；
2. 通用 append 无法产出受保护类别，伪造 repair 历史在运行时被拒；
3. 遗留 `execute_repair`/`append_correction` 仍是永久错误 shim（SAV-010/CPC-012）。

## 5. 证据与阻断

`repair_identity`/`repair_path_closure`/`repair_retention` 全绿；probe #44/#46 固定 permit 私有性。阻断：类别词汇是内部模型而非 wire 冻结；跨进程写许可需要 durable 合同。
