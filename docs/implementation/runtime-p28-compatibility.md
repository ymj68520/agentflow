# P28 兼容性与成熟度（INV-P28-05，规范 §17/§18）

> INTERNAL DRAFT。

## 1. 词汇兼容（additive only）

- 新增 PAV-001..030；AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV 全部保留、不重编号、不改语义；
- `AuditError` 无新增变体（PAV 主要作为 `ProtectedAppendValidationError` 与运行时 detail 标记，TBV-018 继续承载 append 类别拒绝）；
- 破坏性 API 收紧与调用方迁移：
  - 删除 `ProtectedAppendPermit::explicit` → 测试/runner 改走 `for_test_with_handle`（handle 强制）；
  - permit 三个 `for_*` 构造器签名扩展为操作/stream/revision 全绑定（pub(crate)，无 release 调用方）；
  - `commit_in_model` 拒绝受保护类别（PAV-023）→ 受保护提交统一走 `commit_authorization_record + VerifiedCommitTarget`；
  - `commit_authorization_record` 入参由 `VerifiedPreCommitRecord` 改为 `VerifiedCommitTarget`。
- 历史 shim 永久错误保持；P18–P27 投影/门禁/矩阵/oracle 字节零改写。

## 2. 允许的九项模型级声明

PROTECTED_APPEND_PERMIT_PROVENANCE_VERIFIED、TEST_ONLY_PERMIT_ISOLATION_VERIFIED、OPERATION_SCOPED_APPEND_BINDING_VERIFIED、FULL_BINDING_PRECOMMIT_MODEL_VERIFIED、ALTERNATIVE_COMMIT_SURFACES_CLOSED、COMMIT_WITNESS_FACT_SEPARATION_VERIFIED、REPAIR_CORRECTION_PREACTION_MODEL_VERIFIED、DURABLE_PROTOTYPE_READINESS_REVIEWED、RELEASE_SECURITY_SURFACE_TESTED。

## 3. 禁止的九项生产声明

PRODUCTION_AUTHORITY_ROOT_VERIFIED、PRODUCTION_DURABLE_ATOMICITY_VERIFIED、PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED、DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED、EXTERNAL_EXACTLY_ONCE_VERIFIED、CRYPTOGRAPHIC_ANCHOR_VERIFIED、DURABLE_BACKEND_APPROVED、PRODUCTION_SECURITY_CONFORMANCE_VERIFIED、RUNTIME_WIRE_FROZEN。

## 4. 冻结面

22/11/13/5、ABI 775、14 HashV1 domain、Journal/Reducer/P3、Analysis8、portable golden、P17 applied=false、治理四计数 0、RELEASE_BLOCKED 全部保持；无新外部依赖（Cargo.lock 内容 MD5 不变）；无网络/fsync/Signing/Provider。
