# P39 Bootstrap Release-Entry Inventory — 受保护 Bootstrap 恢复入口审计

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NON_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED
>
> 授权：AF-PHASE-P39-EXECUTION@1 §3.2（十六字段）
> 审计对象：所有 Release 可达、且可能读取 Pointer、Generation、
> Snapshot 或 Store Identity 的符号
> 证据锚点：`p39_bootstrap`、`p39_readonly`、`p39_counterexamples`、
> `p39_races`、`p39_liveness`、`p39_regression`（71 集成案）+
> `bov`/`durable::bootstrap`/`p39_matrix` 库单测 +
> `p39-bootstrap-child` 56 独立进程场景 + 208 案独立 oracle

## 0. 审计方法与结论

P33/P38 的两个无锁 `open` 符号保留其历史字节行为（P18..P38 投影
字节不可变），其暴露面在本清单中以 `LEGACY_BOOTSTRAP_ONLY` 诚实
标注；P39 新增的受保护入口 `VerifiedLocalBootstrapSession` 才是带
一致性边界的当前头恢复面。判定原则：

- 任何受保护入口必须先取共享 flock，再读指针；锁对象必须由
  writer/initializer 创建，reader 不得自建；
- 任何失败都是显式 BOV 码，不存在无锁回退；
- bootstrap 只产生只读观察与自包含解码值，写权威仍只来自
  kernel writer guard + disk-head CAS。

## 1. 入口清单（§3.2 十六字段）

### E-01 `durable::VerifiedLocalBootstrapSession::bootstrap_current`（V1/V0 分派）

| 字段 | 值 |
|---|---|
| symbol | `VerifiedLocalBootstrapSession::bootstrap_current` |
| visibility | pub（经 `durable` 重导出） |
| release_reachable | 是 |
| store_identity_source | `ReaderLockRecord.store_identity` 与指针存储身份比对 |
| lock_identity | 持有描述符 `(dev,inode)` 与路径 stat 双校验 |
| pointer_read_location | 取得共享锁之后（`AFTER_BOOTSTRAP_LOCK` 先于 `AFTER_POINTER_READ`） |
| generation_open_location | 同一 guard 内，锁先于 generation open |
| decode_scope | 全量 V1/V0 解码与索引交叉验证在 guard 内完成 |
| guard_release_location | `BEFORE_GUARD_RELEASE` 相位之后，返回仅含自包含解码值 |
| returned_object_capability | `ProtectedBootstrapObservation`：只读视图 + 可选 V1 句柄 |
| write_capability_after_open | 无独立写权威；提交仍需独立 writer guard 与 CAS |
| gc_race_exposure | 协作 GC 被共享锁排除（BR-02/BR-09） |
| actual_test | `bo01..bo16`、`br05`、`rg07` |
| disposition | PROTECTED_BOOTSTRAP |
| evidence_level | LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED |
| residual_blocker | 敌对同 UID 绕过 advisory 协议仍需 OS MAC |

### E-02 `VerifiedLocalBootstrapSession::bootstrap_v1` / `bootstrap_v0`

| 字段 | 值 |
|---|---|
| symbol | `VerifiedLocalBootstrapSession::bootstrap_v1` / `bootstrap_v0` |
| visibility | pub |
| release_reachable | 是 |
| store_identity_source | 同 E-01 |
| lock_identity | 同 E-01 |
| pointer_read_location | 锁内 |
| generation_open_location | 锁内 |
| decode_scope | 锁内；版本不符直接 BOV-043 / BOV-008 |
| guard_release_location | 同 E-01 |
| returned_object_capability | V0 观察不返回写句柄；V1 观察返回受限句柄 |
| write_capability_after_open | V0 无句柄；V1 句柄无 guard 不能提交 |
| gc_race_exposure | 同 E-01 |
| actual_test | `bo12_explicit_version_mismatch`、`rg06_v0_and_v1_classification_distinct` |
| disposition | PROTECTED_BOOTSTRAP |
| evidence_level | LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED |
| residual_blocker | 无新增（同 advisory 范围） |

### E-03 `durable::protected_bootstrap`（顶层准入函数）

| 字段 | 值 |
|---|---|
| symbol | `durable::protected_bootstrap` |
| visibility | pub |
| release_reachable | 是 |
| store_identity_source | admission 分类先校验 owner marker 与指针身份 |
| lock_identity | READY 情形复用 existing-object 共享锁 |
| pointer_read_location | 空/预备店不需要锁；READY 时锁先于指针 |
| generation_open_location | 仅 READY 路径 |
| decode_scope | 委托 E-01 |
| guard_release_location | 会话局部 drop |
| returned_object_capability | `BootstrapOutcome::{EmptyNoPointer,PreparedOnly,Observed}` |
| write_capability_after_open | 无 |
| gc_race_exposure | 无锁对象的已提交 store 直接 BOV-009 |
| actual_test | `bo03`、`bo04`、`gap01`、`br01` |
| disposition | PROTECTED_ENTRY |
| evidence_level | LOCAL_READONLY_LOCK_ADMISSION_VERIFIED |
| residual_blocker | 无 |

### E-04 `durable::classify_bootstrap_admission`

| 字段 | 值 |
|---|---|
| symbol | `classify_bootstrap_admission` |
| visibility | pub |
| release_reachable | 是 |
| store_identity_source | 读 owner marker 与指针存储身份 |
| lock_identity | 不取锁，只输出准入分类 |
| pointer_read_location | 仅存在性与身份检查 |
| generation_open_location | 不打开 generation |
| decode_scope | 无解码 |
| guard_release_location | 无 guard |
| returned_object_capability | `BootstrapAdmission` 枚举（Copy） |
| write_capability_after_open | 无 |
| gc_race_exposure | 分类不触达可回收文件 |
| actual_test | `bo03..bo06`、单测 `empty_and_prepared_store_admission_needs_no_lock` |
| disposition | STRUCTURAL_ADMISSION_CLASSIFIER |
| evidence_level | STRUCTURAL_VERIFIED |
| residual_blocker | 非锁定观察，不应用于并发提交决策 |

### E-05 `durable::classify_bootstrap_access`

| 字段 | 值 |
|---|---|
| symbol | `classify_bootstrap_access` |
| visibility | pub |
| release_reachable | 是 |
| store_identity_source | owner marker |
| lock_identity | 双非阻塞探针（共享再独占），不取长期锁 |
| pointer_read_location | 不读指针 |
| generation_open_location | 不打开 |
| decode_scope | 无 |
| guard_release_location | 探针即时释放 |
| returned_object_capability | `BootstrapAccessVerdict` |
| write_capability_after_open | 无 |
| gc_race_exposure | READER_COEXIST / WRITER_ACTIVE 等稳定类 |
| actual_test | `lv01`、`lv02`、`lv05`、`ro12` |
| disposition | BOUNDED_NONBLOCKING_CLASSIFIER |
| evidence_level | BOUNDED_NONBLOCKING_ADMISSION_VERIFIED |
| residual_blocker | 仅瞬时采样 |

### E-06 `LocalKernelReaderGuard::acquire_readonly_existing`

| 字段 | 值 |
|---|---|
| symbol | `LocalKernelReaderGuard::acquire_readonly_existing` |
| visibility | pub |
| release_reachable | 是（经 bootstrap 会话） |
| store_identity_source | owner marker 校验 |
| lock_identity | `O_RDONLY`、无 `O_CREAT`，共享 flock + 身份双校验 |
| pointer_read_location | 不读指针 |
| generation_open_location | 不打开 |
| decode_scope | 无 |
| guard_release_location | RAII drop / 显式 release |
| returned_object_capability | 共享 guard，无写能力 |
| write_capability_after_open | 无 |
| gc_race_exposure | 缺失对象 BOV-009，权限拒绝 BOV-026，无回退 |
| actual_test | `ro01..ro04`、`ro11`、`ro12`、单测 |
| disposition | LEAST_PRIVILEGE_LOCK_ADMISSION |
| evidence_level | LOCAL_READONLY_LOCK_ADMISSION_VERIFIED |
| residual_blocker | 敌对 unlink/recreate 由 BOV-010/012 捕获 |

### E-07 `LocalKernelReaderGuard::acquire_existing`（协作式读写描述符）

| 字段 | 值 |
|---|---|
| symbol | `LocalKernelReaderGuard::acquire_existing` |
| visibility | pub |
| release_reachable | 是 |
| store_identity_source | owner marker |
| lock_identity | existing-object 共享锁（无创建语义） |
| pointer_read_location | 不直接读 |
| generation_open_location | 不直接打开 |
| decode_scope | 无 |
| guard_release_location | RAII |
| returned_object_capability | 共享 guard |
| write_capability_after_open | 无 |
| gc_race_exposure | 同 E-06 |
| actual_test | `bo01`、`br07` |
| disposition | COOPERATIVE_EXISTING_LOCK |
| evidence_level | LOCAL_BOOTSTRAP_SHARED_LOCK_OBSERVED |
| residual_blocker | 同 advisory 范围 |

### E-08 遗留 `LocalDurableTransactionStore::open`（V1，无锁）

| 字段 | 值 |
|---|---|
| symbol | `LocalDurableTransactionStore::open` |
| visibility | pub |
| release_reachable | 是（P36 历史契约保留） |
| store_identity_source | 指针身份校验保留 |
| lock_identity | **无 flock**（`lock=none`，见 BR-06 可执行反例） |
| pointer_read_location | 无锁直接读 |
| generation_open_location | 无锁直接打开 |
| decode_scope | V1 解码 + 索引验证 |
| guard_release_location | 无 guard |
| returned_object_capability | `DurableTransactionRecoveryOutcome`（含句柄） |
| write_capability_after_open | 提交仍需 writer guard + CAS（DTI-017 防陈旧覆盖） |
| gc_race_exposure | 无一致性边界，仅当前头 bootstrap 语义 |
| actual_test | `br06_legacy_unprotected_counterexample`、`rg04` |
| disposition | LEGACY_BOOTSTRAP_ONLY |
| evidence_level | STRUCTURAL_VERIFIED（暴露已记录、非保护声称） |
| residual_blocker | 并发观察需改走 E-01；敌对行为无防护 |

### E-09 遗留 `LocalFileTransactionStorePrototype::open`（V0，无锁）

| 字段 | 值 |
|---|---|
| symbol | `LocalFileTransactionStorePrototype::open` |
| visibility | pub |
| release_reachable | 是（P33 历史契约保留） |
| store_identity_source | 指针身份校验 |
| lock_identity | 无 flock |
| pointer_read_location | 无锁 |
| generation_open_location | 无锁 |
| decode_scope | V0 帧解码 |
| guard_release_location | 无 guard |
| returned_object_capability | 只读恢复 outcome |
| write_capability_after_open | 无 V1 索引、无迁移 |
| gc_race_exposure | 同 E-08 |
| actual_test | `bo13_no_implicit_v0_to_v1_migration` |
| disposition | LEGACY_BOOTSTRAP_ONLY |
| evidence_level | STRUCTURAL_VERIFIED |
| residual_blocker | 受保护 V0 观察走 E-01（`bo11`） |

### E-10 `p39-bootstrap-child` 子进程入口（进程边界证据）

| 字段 | 值 |
|---|---|
| symbol | bin `p39-bootstrap-child`（bootstrap/hold/stale-hold/gc/...） |
| visibility | 测试专用二进制，非生产面 |
| release_reachable | 仅经测试/独立 oracle 调用 |
| store_identity_source | 命令行参数 + ReaderLockRecord |
| lock_identity | 全部经 E-01..E-07 的公共面 |
| pointer_read_location | 锁内 |
| generation_open_location | 锁内 |
| decode_scope | 锁内 |
| guard_release_location | stdin 行协议屏障，无 sleep |
| returned_object_capability | 行文本 `P39_*`，无描述符逃逸 |
| write_capability_after_open | stale-hold 提交仍走 CAS（DTI-017） |
| gc_race_exposure | 56 个 RUNTIME_PROCESS 场景覆盖 |
| actual_test | `br01..br16`、独立 oracle D/E/G/J 组 |
| disposition | CONTROLLED_CHILD_PROCESS |
| evidence_level | CONTROLLED_BOOTSTRAP_CHILD_RECOVERY_OBSERVED |
| residual_blocker | 非生产权威通道 |

## 2. GAP-P39-01..07 处置总表

| GAP | SUSPECTED 来源 | CONFIRMED 证据 | CLOSED 证据 |
|---|---|---|---|
| GAP-P39-01 | 指针/生成打开竞态 | `gap01`（legacy 在 writer 持锁时仍可读） | 同条件受保护入口 BOV-014 |
| GAP-P39-02 | 半程 bootstrap 读 | 源码相位分析 | `gap02` 相位序 + writer 被拒 |
| GAP-P39-03 | 缺失锁对象 | 源码 | `gap03` BOV-009 且无创建 |
| GAP-P39-04 | 锁路径替换 | 源码 | `gap04`/`br14` BOV-010/012 |
| GAP-P39-05 | 陈旧句柄覆盖 | 源码 | `gap05`/`br11` DTI-017（BOV-041 类） |
| GAP-P39-06 | 只读权限错配 | 源码 | `gap06`/`ro01..ro12` |
| GAP-P39-07 | 锁升级自死锁 | 源码 | `gap07` 无升级 API + BOV-039 |

## 3. 非声称（治理上限）

- 本清单不证明敌对同 UID 隔离（BOV-053，需 OS MAC）；
- 不证明生产读线性化（BOV-054，需生产权威后端）；
- 不证明断电持久性（BOV-055，未授权块设备实验）；
- release readiness 恒为 `RELEASE_BLOCKED`（BOV-056）。
