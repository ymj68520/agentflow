# P27 兼容性与成熟度（INV-P27-06/08）

> INTERNAL DRAFT。

## 1. 词汇兼容（additive only）

- 新增 TBV-001..028，既有 AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV 全部保留、不重编号、不改语义；
- `AuditError` 仅新增一个变体 `ProtectedAppendRequiresPermit`（code=TBV-018），既有 code() 分支不变；
- `AuthorityFreshnessFault` 的 FTV/ECV 双映射未动，P25/P26 语料与投影字节零改写；
- `GrantAuthorityBinding` 由字面量结构改为密封类型，但保留全部只读访问器，新增可信/不可信两个显式构造器。

## 2. API 迁移事实

| 旧形态（P26） | P27 形态 |
|---|---|
| `AdmissionTransactionRequest.authority_snapshot: &AuthoritySnapshot` | `authority_source: &TestAuthoritySourceRegistry` + `authority_handle: &VerifiedAuthoritySnapshotHandle` |
| `execute_repair_authorized(&mut stream, …, &mut proof_registry)` | `execute_repair_authorized(&mut RepairTransactionLedger, &RepairTransactionIdentity, …, &source, &handle, …)` |
| `RepairTransactionCoordinator::execute_borrowed`（pub(crate)） | 私有 `RepairTransactionLedger::prepare_borrowed` + 聚合 `commit` |
| `AuditStream::append` 可写任意类别 | 受保护类别必须 `append_protected` + `ProtectedAppendPermit` |
| `commit_in_model` 不校验 canonical | 受保护类别内置 parser 门 + 专用 `commit_authorization_record` |

历史 shim（`execute_repair` 永远 SAV-010、`append_correction` 永远 CPC-012、`issue_proof` 永远 AEV-008）保持永久错误，不回退为可用入口。

## 3. 允许的模型级声明（9 项）

TRUSTED_AUTHORITY_SOURCE_MODEL_VERIFIED、AUTHORITY_SNAPSHOT_PROVENANCE_VERIFIED、COMMIT_AUTHORITY_REVISION_MODEL_VERIFIED、REPAIR_TRANSACTION_IDENTITY_CLOSED、REPAIR_LEDGER_COMMIT_FACT_VERIFIED、CANONICAL_PRECOMMIT_ENFORCEMENT_VERIFIED、SECURITY_FACT_SEPARATION_VERIFIED、DURABLE_PROTOTYPE_CONTRACT_REVIEWED、RELEASE_SECURITY_SURFACE_TESTED。

## 4. 禁止的生产声明（7 项）

PRODUCTION_AUTHORITY_ROOT_VERIFIED、PRODUCTION_DURABLE_ATOMICITY_VERIFIED、PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED、DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED、DURABLE_BACKEND_APPROVED、EXTERNAL_EXACTLY_ONCE_VERIFIED、RUNTIME_WIRE_FROZEN。

## 5. 冻结面

22/11/13/5 词汇、ABI 775、14 HashV1 domain、Journal/Reducer/P3、Analysis8、portable golden、P17 patch（applied=false）、治理四计数（全 0）、RELEASE_BLOCKED 全部保持；无新外部依赖，无网络/fsync/Signing/Provider 调用。
