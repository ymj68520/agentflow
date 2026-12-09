# Phase Spec P40 — Legacy Bootstrap Retirement / Protected Recovery Entry Unification — Report

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NON_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED.

## A. Environment / Git

| 项 | 值 |
| --- | --- |
| git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c743cc327`（P40 为增量提交，无历史对象改写） |
| branch | `linux/linux-primary-migration` |
| porcelain 非 target 路径 | 412（395 untracked + 17 tracked-modified；P39 终态为 393/17，净增 P40 工件） |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（与 P39 一致，无新依赖） |
| 工具链 | rustc/cargo 1.96.1 stable；`--locked --offline -j 1`；MSRV `rust-version="1.89"`；`RUST_TEST_THREADS=2`；`python3 -I` |

## B. Authorization / Scope

P40 由 `AF-PHASE-P40-EXECUTION@1` 授权，关闭 P39 保留的两个无锁 `open`
成功面。实验权限维持在受限本地文件 I/O、协作式 flock、受控子进程；未授权
真实断电、生产后端、网络或 OS 强制访问控制。

## C. P39 Evidence Reconciliation（补遗见 `AF-PHASE-P39-FINAL-EVIDENCE-ADDENDUM@1`）

- EA-01：P39 两个 `open` 在已提交头上仍可无锁成功（`GAP-01`/`BR-06` 可执行反例），P40 将其退役为 EBV-001/002 失败关闭。
- EA-02：四级合同审计确认无规范合同要求无锁成功，冲突数 0。
- EA-03：门注册表动态枚举；P39 终态 1 aggregate + 30 specialized，P40 增至 1 + 31。
- EA-04：受控 SIGKILL 测试在未设 `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 时保持 NOT_RUN。
- EA-05：原始证据均可经 cargo / spec-check / python 驱动复现。
- EA-06：冻结计数（journal 22 / opcode 13 / domain 14 / rules 531 / spec-id 74 / ABI 775）保持。

## D. Executable GAP Closure

P39 的可执行无锁反例在 P40 翻转：`p39-bootstrap-child legacy-open` 与
`GAP-01`/`BR-06` 现在断言 `EBV-001`（rc≠0），受保护 `bootstrap` 仍以
`BOV-014` 在写者持锁时失败。无新增可执行无锁成功路径。

## E. Four-Level Compatibility

冻结机器工件（P18–P39 JSON、投影、canonical journal、hash domain）逐字节不变
（`09-historical-corpus-md5.txt` 与 P39 记录一致）。变更仅落在 UNFROZEN_RUST_API
的两个 `open` 符号；HISTORICAL_TEST_EXPECTATION 以 before/after 语义迁移；
NORMATIVE 冲突为 0。

## F. Legacy Success Retirement

| 入口 | 已提交头行为 | 无指针行为 | 诊断 |
| --- | --- | --- | --- |
| `LocalDurableTransactionStore::open` | 失败关闭，无生成打开/解码 | 观察性 empty/prepared，无句柄/状态 | EBV-001（`DurableTransactionError::Entry`） |
| `LocalFileTransactionStorePrototype::open` | 失败关闭，无快照锁外读 | 观察性 empty/prepared | EBV-002（`DLV::LegacyBootstrapEntry`，DLV-001/048 字符串钉保持） |

## G. Protected Observation Unification

所有已提交头成功恢复统一经 `VerifiedLocalBootstrapSession`：锁先于指针、
指针先于生成、生成先于快照解码、守护覆盖完整解码。新增权威自由的
`classify_v0_static`/`classify_v1_static`（`static_classification.rs`），其
`LegacyStaticObservation` 仅承载事实字段，无句柄、无受保护状态、无写能力。

## H. Caller Migration（约 60 处）

- 需句柄/状态 → 受保护 session（`p3x_common::open_v1/open_handle` 与 af-spec 门 oracle）。
- 腐败/版本/诊断 → 静态分类器（保留精确 DTI/DLV 码）。
- 空/预备沙箱 → 保留观察性 `open`。
- 写者持锁期间的恢复读 → 将 guard 作用域收敛到读之前释放。
- 监督进程 `crash/store::reopen`、`crash/child` 与 p36/p37/p39 子进程迁移完成。

## I. Classifier TOCTOU / Concurrent Initialization

CT-01..CT-12 证明非锁分类器仅产出观察结论，权威决策须在 guard 内重验；
CI-01..CI-04 证明双初始化无法各持一个稳定锁对象，缺锁不被自建（EBV-017..024）。

## J. Recovery Error / V0-V1

七组禁止回退映射均无成功生产者（ER-01..ER-07）：错误不映射为空存储/不提交/
安全重放/隐式升级；ACK UNKNOWN 保持显式。V0 头在 V1 边界仍为
`LegacyV0WithoutIndex`，不隐式升级（LE-13/14，门 Q-10/Q-13/Q-14）。

## K. EBV Diagnostic Family & F48/T28 Matrix

`ebv.rs` 定义连续唯一 EBV-001..048（全仓前缀审计无冲突），分七组。
`p40_matrix.rs` 产出 48 故障行（每行 1:1 映射真实测试与 EBV 码）与 28 威胁行，
库单测校验维度、唯一性与已知码成员关系。

## L. Gate 32

新门 `release-bootstrap-entry-closure`（dispatch 第 32 项）三阶段全绿：
模型 0 错误；嵌入式 23 判决（17 RUNTIME + 1 RUNTIME_PROCESS + 4 STRUCTURAL +
2 EVIDENCE）全过；8 投影字节比对 8/8。决定性机字段：无守卫成功/未解释成功均 0、
指针/生成/解码锁外成功均 0、分类器写/恢复权威 false、回退与 V0 升级 REJECT、
非声称恒 false、`release_readiness=RELEASE_BLOCKED`。

## M. Independent Python Oracle

`tools/release-bootstrap-entry-oracle.py`（stdlib-only，`python3 -I`）产出
216 案：86 RUNTIME、60 RUNTIME_PROCESS、50 STRUCTURAL、20 EVIDENCE，
failed=0；17 篡改场景全部 FAIL-CLOSED（严格语料校验器检测）。工件写入
`drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json`。

## N. Release Probe Surface

独立编译探针 192 → 204（新增 193..204），每探针隔离编译：
**204/204 INDEPENDENTLY_VERIFIED，0 环境错误**。编译探针不替代运行时拒绝
（LE 套件提供真实 EBV 执行）。工作区无 `[features]`，`--all-features` 无可乘之机。

## O. Engineering Acceptance

| 项 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | rc=0 |
| workspace clippy `-D warnings --all-targets --all-features` | rc=0 |
| af-audit-runtime 包测试 | 1037 passed / 0 failed（P39 989 + 48 新） |
| workspace 全量测试 | **2475 passed / 0 failed**（P39 2427 + 48），281 result lines |
| doctest | 8/8 |
| release build（af-audit-runtime） | rc=0 |
| gate sweep | PASS（1 aggregate + 31 specialized） |
| 历史语料 / Cargo.lock | 逐字节 / md5 不变 |

## P. Frozen Surfaces & Governance

journal/opcode/domain/rules/spec-id/ABI 计数与治理四计数（ratified=0、
field-closed=0、machine-registered=0、conformance-frozen=0）保持；治理非声称
（敌对同 UID、生产线性化、断电耐用性）仍 UNVERIFIED/BLOCKED。

## Q. Residual Risks

- 协作式 advisory flock 不阻止敌对同 UID 进程（需 OS MAC）。
- 生产读线性化、真实块设备断电、生产权威后端仍 BLOCKED/UNVERIFIED。
- 静态分类器非原子，权威仍依赖受保护 session 的重验。
- 非锁分类不提供未来仍为当前头的保证。

## R. Next-Phase Inputs (P41+)

OS MAC 评估、生产持久化后端、真实断电实验、分布式协调、对外发布身份/能力合同。

## S. Stop

P40 停止于本地闭包，不做 commit/push/merge，不接入生产。

## T. Next-Phase Instructions / Stop

阶段停止点满足 `AF-PHASE-P40-EXECUTION@1` §22；下一次响应直接给出 P41 指令。

## 阶段裁定

**`P40_RELEASE_BOOTSTRAP_OWNERSHIP_CLOSURE_VERIFIED`**

适用范围严格限制为：协作式 Linux 进程、advisory 共享/独占 flock、只读既有对象锁、
非阻塞有界准入、权威自由静态分类与 disk-head CAS 防陈旧覆盖。敌对同 UID 隔离、
生产读线性化、真实断电耐用性仍 UNVERIFIED；发布就绪保持 **RELEASE_BLOCKED**。
