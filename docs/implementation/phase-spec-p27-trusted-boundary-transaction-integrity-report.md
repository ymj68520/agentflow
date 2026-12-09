# P27 阶段报告：Trusted Authority Boundary / Repair Transaction Identity / Canonical Pre-commit

> 文档编号：AF-PHASE-P27-REPORT@1
> 日期：2026-11-09
> 范围：INV-P27-01..05；规范 §0–§23 全任务；仅内部模型，零生产后端、零 fsync/网络/Provider/Signing。
> 纪律：零 commit/push/merge；RUST_TEST_THREADS=2、`-j 1`、offline；冻结面零修改。

## A. Environment / Git

- 本地（rustc 1.96.1）与 fwq（rustc 1.91.1）双工具链；P27 复核基线：HEAD 未移动，manifest 聚合 MD5 `4736ed9e…`，577 路径（17 tracked M / 560 untracked），Cargo.lock MD5 `bb48df48…`。
- fwq 当前 rw、519 GiB 可用、inode 空闲；P25 ext4 `emergency_ro` 作为环境风险保留登记，未执行 fsck/remount/fsync 实验。
- 新增模块不触碰 Canonical Journal/Reducer/P3/Analysis8/portable golden。

## B. Authorization Audit（INV-P27-01）

`AuthoritySnapshot` 的自证路径（pub 构造 + pub 字段 + 字面量 binding）被 `TestAuthoritySourceRegistry` 取代为唯一可信来源：四级 `AuthorityProvenanceLevel`、单调 `AuthoritySourceRevision`、密封 `VerifiedAuthoritySnapshotHandle`、无变体 `ProductionAuthorityRoot`。`GrantAuthorityBinding` 字段收窄为 `pub(crate)`，区分 `for_trusted_source` 与 `untrusted_caller_supplied`。测试 `trusted_authority` 11 项固定 TBV-001..012 全部负例与可信正例。

## C. Trust Surface Audit（INV-P27-01/02/03）

入口清单见 `p27-trust-and-transaction-entry-inventory.md`，无 UNVERIFIED 受保护写入口。关键闭包：snapshot 必须经 registry handle；repair 必须经聚合 ledger 与显式身份；受保护记录类别必须经 `ProtectedAppendPermit`；模型事实必须经 canonical 提交前门。

## D. Snapshot Provenance

`publish` 拥有修订号唯一推进权；handle 不可 Clone、跨 publish 后解析失败（TBV-005）；外来 registry 失败（TBV-006）；store 绑定不匹配失败（TBV-010）。来源守卫位于 ECV 新鲜性守卫之前，两层诊断互不覆盖。

## E. Commit Authority Boundary（AS-01..12）

`InMemoryTransactionBackend::run` 的请求类型以 `authority_source`+`authority_handle` 取代裸 snapshot；`verify_source` → `check` → 单一 swap 的顺序在类型与运行时双重固定。da_transaction 12 项历史故障注入在新来源模型下全部保持原 AEV 诊断。

## F. Repair Transaction Identity（INV-P27-02，RI-01..16）

`RepairTransactionLedger` 聚合 stream/proof registry/committed index/proof→事务索引，一次 `*self = candidate` 发布。扁平入口与 coordinator 共用身份、指纹、恢复事实；空身份 TBV-013、材料冲突 TBV-014、proof 跨事务 TBV-015、绕索引 TBV-016、无提交消费 TBV-017。`repair_identity` 9 项与四个历史 repair 测试套件全绿。

## G. Repair Ledger / Direct Write Surface（TBV-018）

`AuditStream::append` 拒绝三类受保护记录；`append_protected` 要求类别匹配的密封 permit。correction 与 pre-action recorder 分别经 `for_correction`/`for_pre_action` 接线；通用投影路径不受影响（§7.2 General vs Repair-specific 区分）。

## H. Repair Recovery

未知身份 → VOLATILE_STATE_LOST 而非 NOT_APPLIED；ACK 丢失只查询不重放；R-B 部分提交标记保持；内存索引销毁不可重建被诚实登记。

## I. Canonical Pre-commit（INV-P27-03，CB-01..10）

`VerifiedPreCommitRecord::verify` 在任何 ModelCommitFact 之前完成 strict parser、全宽 commitment、record/key 一致性校验；`commit_authorization_record` 以活流交叉核对；通用 `commit_in_model` 对受保护类别内置 parser 门；P26 witness 门保留为第二独立层。`canonical_precommit` 8 项固定 TBV-019..023 与事实前置拦截。

## J. Commit / Witness Separation

`TestCommitAuthority` 的 staged/fact/witness 三阶段与七事实平面解耦；witness 签发仍要求 queryable fact，但 fact 本身不再能由非规范受保护材料创建。

## K. Security Fact Separation（INV-P27-04）

七平面 `SecurityFactTable` 要求逐平面独立证据；TBV-024（audit≠admission）、TBV-025（UNKNOWN 不降级）、TBV-026（缺证据保持 UNKNOWN）三个守卫，`security_fact_separation` 6 项。

## L. Crash / Recovery Cross-plane

四平面扩展为七平面且不合并；D-B/D-C 边界、outbox 非 journal、易失诚实性全部保持；H 组 oracle 10 case。

## M. Durable Prototype Admission（INV-P27-05）

六态证据标签复核 20 字段 + 15 合同 + 12 资源约束（47 行）；环境证据显式携带 emergency_ro 历史；裁定恒 PARTIAL；TBV-027 阻断过度声称。`durable_prototype_admission` 6 项。

## N. Release API Isolation

release probe 36 → 48 个连续编号编译负例，verify.sh 白名单错误码（E0603/E0599/E0616/E0624/E0308/E0605/E0596/E0433）全部观察到；环境性 E0432 被显式排除。新增密封类型（handle/revision/identity/permit/verified record/committed fact/ledger 字段）均有对应负例。

## O. Independent Oracle（112 case）

`tools/trusted-boundary-transaction-oracle.py` 仅用 stdlib、不读 Rust；A12/B12/C10/D12/E12/F10/G10/H10/I12/J12 = 112，全部 BLOCKED；runner 校验状态标记、精确生成器来源、GOLDEN_FROZEN 冒充；四类篡改负例（期望码/来源/marker/golden）在 af-spec 集成测试中失败关闭。

## P. Spec-Check Gate 19

新子命令 `trusted-boundary-transaction`：模型校验 0 错误 → 112 oracle 0 失败 → 8 投影字节比对。19/19 门禁本地全 EXIT=0；既有 18 门禁与 P18–P26 语料零改写。

## Q. Test Gate

工作区 1712 → **1765 passed / 0 failed / 0 ignored**，结果行 204 → 211；新增 6 个 runtime 测试二进制（44 测试）+ 1 个 af-spec 二进制（9 测试）；runtime doctest 8/8 compile_fail；clippy `--workspace --all-targets` 0 警告；fmt 干净。

## R. Compatibility

TBV 纯新增；AEV/FTV/ECV/SAV/MGV/PBV/AHV/AUV/CPC 全部保留；P23–P26 corpus MD5 保持；22/11/13/5 词汇、ABI 775、14 digest domain、P17 applied=false 不变；无新外部依赖。

## S. Residual Risks

进程内任意代码执行（T18）；跨进程权威线性化/durable 单用途/外部 exactly-once 全部 BLOCKED；fwq emergency_ro 历史未结；生产权威根、durable ACK、正式 wire 类别词汇缺失。

## T. Next-phase Inputs

生产权威根与跨进程信任需独立授权；durable 原型 READY_FOR_REVIEW 需机器合同、专用分区与管理员批准；受限 fsync/rename 实验在批准前不得启动；RELEASE_BLOCKED 与治理四计数 0 保持。
