# P29 Repair / Correction / Pre-action 三条写入路径

> INTERNAL DRAFT。三条内部 issuer 路径全部接入操作级消费验证，通用审计投影路径保持不变。

## 1. Repair（`repair_transaction.rs`）

- 既有防护保持：`RepairTransactionIdentity`、proof 单一用途索引（TBV-015）、身份冲突索引（TBV-014）、clone-and-swap 单 aggregate 提交、R-B 部分提交标记。
- P29 增量：permit 绑定精确材料指纹；swap 前以 `for_authority_issued` 上下文（revision=proof 上下文修订，run/epoch 来自 `EvidenceResolutionContext`）运行纯 `PermitConsumptionLedger::verify`，PCV 错误以 code 写入 `RepairOperationAuthorizationRequired` detail。
- proof 索引仍是证明级单一用途所有者，消费验证是附加层，不重复持有账本。

## 2. Correction（`repair.rs::append_correction_authorized`）

- 签名增加第 5 参 `&mut PermitConsumptionLedger`；PBV-017 的 stream/seq/evidence 前置检查不变。
- permit 的 `authority_reference` 与请求必须逐字一致；材料指纹绑定后，target seq 重绑定在消费点被 PCV-016/020 阻断。
- 同一 correction permit 不能服务两个 append 身份（PCV-019，`rebind_matrix::ob11` 与 oracle D 组）。

## 3. Pre-action（`recorder.rs`）

- `AuditRecorder` 新增 `permit_ledger: PermitConsumptionLedger` 字段与 `permit_ledger()` 恢复查询访问器。
- 准入 permit 的 action id 相等检查（MGV 平面）之后，材料绑定 permit 经 `consume_and_append` 落账；PCV 错误映射为 `ProtectedAppendRequiresPermit` detail。
- 审计记录提交不证明 action 已启动：`protected_action_count` 仍只由 action 平面推进，事实平面分离不变。

## 4. 通用路径不回归

- `AuditStream::append` 对三类受保护类别仍返回 TBV-018；
- `PRIMARY_EVIDENCE_PROJECTION`、seed/other 测试记录继续走通用入口；
- `db_dc_compatibility`、`crash_recovery`、`closure_recovery` 等历史测试全部保持绿色。

## 5. 剩余阻断

三条路径的权威修订来自内存中的密封权威对象；无持久 issuer 状态；correction 账本由调用方持有，跨调用的单一用途语义取决于账本生命周期。
