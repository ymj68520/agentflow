# P28 Protected Permit 来源闭包（INV-P28-01，PAV-001..007）

> INTERNAL DRAFT。源码：`stream.rs`（`ProtectedAppendPermit`/`ProtectedOperation`/`ProtectedPermitProvenance`/`ProtectedOperationBinding`）。

## 1. 已确认缺口（source → previous gap）

P27 的 `ProtectedAppendPermit::explicit(category, reference)` 是 `pub` 工厂，仅校验类别成员与非空字符串。release 依赖方无需任何 proof/registry/operation 即可产出三类受保护写许可，且 permit 可 Clone、可跨 stream 使用、与权威撤销无关。可执行反例见 `p28-protected-entry-surface-inventory.md` GAP-1。

## 2. 闭包实现

- **删除 `explicit` 字符串工厂**（PAV-001）：任意非空引用不再能产生写资格。
- **密封操作绑定** `ProtectedOperationBinding`：私有字段 `operation_id/authority_reference/stream_identity/authority_revision`，外部不可重绑定（PAV-007）。
- **闭合操作枚举** `ProtectedOperation`（RepairBackfill/Correction/PreActionDurable），`from_category` 对非受保护字符串返回 `None`。
- **来源枚举** `ProtectedPermitProvenance`：`AuthorityIssued`（三个 pub(crate) issuer）与 `TestOnlyHandle`（唯一公开工厂）。
- **TEST_ONLY 工厂** `for_test_with_handle(..., handle: &VerifiedAuthoritySnapshotHandle)`：强制 P27 registry 签发的 handle，产出永久标记 TestOnlyHandle 的许可，不能提升为生产权威（PAV-002）。无 feature 门、无 `cfg(test)` 边界问题——集成测试通过公开 registry API 获得 handle。
- **生产路径不变**：`for_repair/for_correction/for_pre_action` 保持 `pub(crate)`，分别由 repair ledger、correction authority、pre-action recorder 在结构化检查后调用。

## 3. 证据

`protected_permit.rs` 7 项；probe #49（工厂不存在 E0599）、#50（绑定私有 E0616）、#51（来源不可改写）、#57（PAV 不可外部构造）。残余风险：单进程内任意代码执行在模型外；生产权威根仍不可构造。
