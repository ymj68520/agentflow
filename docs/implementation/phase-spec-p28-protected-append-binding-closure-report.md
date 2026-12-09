# P28 阶段报告：Protected Permit Provenance / Full Binding Commit Closure / Durable Prototype Readiness

> 文档编号：AF-PHASE-P28-REPORT@1，日期：2026-11-09
> 范围：INV-P28-01..05；仅内部模型，零真实持久化、零 fsync/网络/Provider/Signing；零 commit/push/merge。

## A. Environment / Git

双机 HEAD 均为 `af141eaa3b3c45cb7aad2b683792efc5c79cc327`；P27 基线 manifest `6493ff96…`、617 路径（17 M / 600 untracked）、Cargo.lock `bb48df48…` 复核一致。本地 rustc 1.96.1，fwq rustc 1.91.1；fwq rw、518 GiB 可用、inode 空闲，P25 emergency_ro 保留为环境历史。

## B. Authorization Audit

允许：收紧未冻结内部 API、关闭不安全 permit 构造器、统一受保护写入 validator、强化 model commit、新增 PAV/矩阵/oracle/probe/drafts。禁止：SQL/NoSQL/文件持久后端、fsync/rename 实验、跨进程 store、生产 Provider、KMS/HSM/Signing、AFIDL/HashV1 变更、Journal/Reducer/P3/Registry/Analysis8/Golden 修改、RATIFIED、自动进入 P29。

## C. Protected Entry Surface

`p28-protected-entry-surface-inventory.md` 给出 13 个入口（E-01..E-13）的 visibility/caller/权威来源/permit 来源/绑定/状态所有者/突变边界/事实可达性/旁路状态，无 UNVERIFIED 入口。确认两个真实 P0 缺口：GAP-1（explicit 字符串工厂）、GAP-2（受保护 commit 仅编码校验）。

## D. Permit Provenance（INV-P28-01）

删除 `ProtectedAppendPermit::explicit`；permit 重构为 `ProtectedOperation`（三变体闭合枚举）+ 密封 `ProtectedOperationBinding`（operation/authority/stream/revision）+ `ProtectedPermitProvenance`（AuthorityIssued/TestOnlyHandle）。唯一公开测试工厂 `for_test_with_handle` 强制 P27 registry handle（PAV-001/002）。

## E. Operation Binding（INV-P28-03）

`append_protected` 校验类别匹配（PAV-008）与 stream 身份匹配（PAV-010）；三个 pub(crate) issuer 分别绑定 repair proof、correction authority、admission permit 的完整上下文。PC-01..12 反例由 `protected_identity_matrix` 与 `protected_permit` 固定。

## F. Repair / Correction / Pre-action

三条写入路径全部经统一 permit 模型：repair ledger 单一聚合 swap；correction 结构化权威；recorder 准入 permit。通用 `PRIMARY_EVIDENCE_PROJECTION`/seed 记录保持通用 append，不受影响（规范 §6.4）。

## G. Full Binding Audit（INV-P28-02）

明确区分 Encoding Validation（parser/长度/十六进制/边界）与 Authorization Binding Validation（commitment 重算、活记录指纹、action/intent/run/epoch、stream/seq/head、操作与 proof 范围）。新增 `commit_binding.rs`：`record_core_fingerprint` 与密封 `VerifiedCommitTarget`。

## H. Commit Entry Enforcement

`commit_in_model` 对受保护类别硬拒绝（PAV-023）；`commit_authorization_record` 改要求 `VerifiedCommitTarget`，校验 stream/seq/key/指纹/commitment 后才插入事实。非法材料在 MODEL_COMMIT_FACT_CREATED 之前失败，无 fact/witness/admission/action start/历史修改。

## I. VerifiedPreCommitRecord Scope

verified 材料不再能跨记录重用：target 固定 stream 身份、seq、record key、记录指纹与 binding commitment（PAV-017）；P27 的 pre-commit 门保留为材料级验证，P28 target 门补上活记录级验证。

## J. Commit Fact / Witness

P26 witness parser 门作为第二道独立复核保留；PAV-021（fact≠witness）、PAV-022（witness≠admission）由七事实平面与独立签发路径保证。

## K. Admission / Action / Outcome

七事实平面保持独立证据；admission 只能由 mandatory gate 产生；provider invocation 与 outcome 永远不可从其他平面推断；UNKNOWN 不降级。

## L. Crash / Recovery

ACK 丢失只查询（PAV-025）；UNKNOWN/RECONCILIATION_REQUIRED/VOLATILE_STATE_LOST 纪律保持；ledger 单次 swap 消除多赋值窗口；R-B/D-C 边界不回归。

## M. D-B / D-C Compatibility

R-B 部分提交标记与 D-C outbox（非 journal、无 provider 合同则 AEV-023 拒绝）全部保持；db_dc_compatibility、crash_matrix 回归全绿。

## N. Durable Prototype Readiness（INV-P28-05）

47 行六态复核（20 字段+15 合同+12 约束）；emergency_ro 历史保留；裁定恒 PARTIAL；PAV-026/027/028 阻断过度声称；本阶段不实施任何后端。

## O. Release API

probe 48 → **60 个连续编号编译负例**，verify.sh PASS；新增 #49-60 覆盖 removed factory、密封绑定、来源不可改写、闭合操作枚举、伪造 target/fact/PAV/矩阵行、外来 stream、类型冒充。错误码全部落在白名单（E0603/E0599/E0616/E0308/E0624/E0605/E0596/E0433/E0559/E0560），无环境性 E0432。

## P. Independent Oracle

`tools/protected-append-binding-closure-oracle.py`（stdlib，不读 Rust）：A12/B12/C14/D12/E14/F12/G10/H12/I12/J10 = **120 case**，全 BLOCKED；runner 校验状态标记、精确生成器来源、GOLDEN_FROZEN 冒充；四类篡改负例（期望码/来源/marker/golden）在 af-spec 集成测试中失败关闭。

## Q. Test Gate

工作区 1765 → **1799 passed / 0 failed / 0 ignored**，结果行 211 → 216；新增 4 个 runtime 二进制（25 测试：protected_permit 7、full_binding_commit 6、protected_identity_matrix 8、p28_matrix 4）+ 1 个 af-spec 二进制（9 测试）；runtime doctest 8/8；clippy `--workspace --all-targets` 0 警告；fmt 干净；release 构建成功。

## R. Compatibility / Readiness

PAV 纯新增，十个历史诊断族全部保留；P18–P27 corpus/投影零改写；22/11/13/5、ABI 775、14 domain、P17 applied=false 不变；无新外部依赖；九项允许/九项禁止成熟度声明写入 approval 投影；RELEASE_BLOCKED 保持。

## S. Residual Risks

进程内任意代码执行（T20）；跨进程权威/durable 单用途/外部 exactly-once/生产 ACK/加密锚点全部 BLOCKED；fwq emergency_ro 未结；permit/索引/target 均为内存态；类别词汇为内部草案而非 wire 冻结。

## T. Next-phase Inputs

受限本地持久化原型需独立授权（机器合同、专用分区、管理员批准齐备后才可申请）；生产权威根与跨进程信任需单独设计；当前不具备进入 P29 或实施真实 durable backend 的条件。
