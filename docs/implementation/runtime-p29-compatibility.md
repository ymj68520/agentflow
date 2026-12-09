# P29 兼容性与成熟度声明（runtime-p29-compatibility）

> INTERNAL DRAFT，RELEASE_BLOCKED。

## 1. 词汇兼容（additive only）

- 新增 PCV-001..032 诊断族；OCV 前缀经仓库审计确认已被 `af-spec::runtime_oracle` 占用（OCV-001..008），按规范 §11 改用 PCV，OCV 一字未改。
- AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV 全部保留不重编号；`AuditError` 无新变体，PCV 通过既有 `ProtectedAppendRequiresPermit` 的 detail 或独立 Result 类型承载。
- 诊断模块新增 `pcv.rs`、`capability.rs`、`consumption.rs`、`p29_matrix.rs`；无诊断只存在于投影的情况，每个拒绝都有运行时路径与测试引用。

## 2. 破坏性 API 收紧与迁移对照

| 变化 | 性质 | 迁移 |
|---|---|---|
| `ProtectedAppendPermit::for_*` 增加 `record_binding` 参 | 签名扩展 | 传入 `record_material_fingerprint(core)` |
| `for_test_with_handle` 增加材料绑定参 | 签名扩展 | 同上 |
| `AuditStream::append_protected` 改 pub(crate) | 可见性收紧 | 外部改用 `PermitConsumptionLedger::consume_and_append` |
| `append_correction_authorized` 增加账本参 | 签名扩展 | 调用方持有 `PermitConsumptionLedger` |
| `commit_authorization_record` 增 domain/tx/revision 参，错误类型 PAV→PCV | 签名+错误类型 | 经 `VerifiedPermitDomain` 与 target 新字段提交 |
| `VerifiedCommitTarget::verify` 增 revision/tx 参 | 签名扩展 | 传入当前修订与事务身份 |

测试与 af-spec fixture 已全量迁移；历史投影字节零改写。

## 3. 冻结面

22 journal events / 11 commands / 13 opcodes / 5 decisions 不变；ABI 775 不变；14 个 HashV1 domain 不新增；P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied=false` 不变；Canonical Journal/Reducer/P3、portable golden、Analysis8 未触碰。Cargo.lock 内容 MD5 与 P28 基线一致（无新外部依赖）。

## 4. 测试规模

- 工作区 1799 → 1860 通过（+61），0 failed/0 ignored；结果行 216 → 223；runtime doctest 8/8 不变；
- runtime 新增 6 个集成测试二进制（capability_domain 8、operation_consumption 12、rebind_matrix 16、commit_freshness 6、p29_matrix 4、release_runtime_surface 3）加 capability 库内单测 2；af-spec 新增 gate 测试 10；
- release probe 60 → 72 连续编号负例，verify.sh PASS；
- fmt 干净、`clippy --workspace --all-targets --all-features -D warnings` 零警告；21 个 spec-check 门禁全 EXIT=0。

## 5. 允许的十项模型级声明

TEST_CAPABILITY_DOMAIN_MODEL_VERIFIED、TEST_ONLY_AUTHORITY_BOUNDARY_VERIFIED、PERMIT_ISSUER_PROVENANCE_VERIFIED、OPERATION_BOUND_CONSUMPTION_VERIFIED、PROTECTED_APPEND_CONSUMPTION_MODEL_VERIFIED、COMMIT_TARGET_FRESHNESS_VERIFIED、PERMIT_REPLAY_RECOVERY_MODEL_VERIFIED、SECURITY_FACT_SEPARATION_VERIFIED、DURABLE_PROTOTYPE_PREFLIGHT_REVIEWED、RELEASE_SECURITY_SURFACE_TESTED。

## 6. 禁止的九项生产声明

PRODUCTION_AUTHORITY_ROOT_VERIFIED、PRODUCTION_DURABLE_ATOMICITY_VERIFIED、PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED、DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED、EXTERNAL_EXACTLY_ONCE_VERIFIED、CRYPTOGRAPHIC_ANCHOR_VERIFIED、DURABLE_BACKEND_APPROVED、PRODUCTION_SECURITY_CONFORMANCE_VERIFIED、RUNTIME_WIRE_FROZEN 全部不可达；治理四计数保持 0。
