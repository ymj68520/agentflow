# P30 阶段报告：Single-host Transaction Integrity / Operation-bound
# Permit Consumption — Recovery Lineage（A–T）

> INTERNAL DRAFT / RELEASE_BLOCKED；单 Linux 主机，2026-11-09/10 执行。

## A. Environment / Git

- HEAD `af141eaa3b3c45cb7aad2b683792efc5c727cc327`，分支 linux/linux-primary-migration。
- 工具链 rustc 1.96.1（cargo 1.96.1），Python 3.12.3；离线、`-j 1`、`RUST_TEST_THREADS=2`。
- Cargo.lock MD5 `bb48df4897a17ca3d2281e303f6250f0`（与 P29 基线一致，无新依赖）。

## B. Authorization Audit

六个审计缺口（GAP-P30-1..6）全部闭合，闭合机制、TIV 码与测试见
`p30-transaction-state-ownership-inventory.md` 闭包记录。

## C. State Ownership

追加平面由 `ProtectedAppendTransactionCoordinator` 单一所有；提交平面由
`CommitAuthorityWorkingSet` 单一所有；repair 与 D-A 后端保留既有单聚合范式。

## D. Protected Append Atomicity

十阶段故障流水线，七阶段发布前注入均证明零突变；AT-01..12 全部落地
（12 外部 + 6 单元测试）。

## E. Commit Fact Integrity

fact/domain/protected_index/transaction_index 同候选发布；双向扫描覆盖
TIV-009..015；CF-01..12 落地（7 外部 + 5 单元）。

## F. Authority Revision

密封 `CurrentAuthorityRevision` 取代裸 u64；AR-01..08/10 落地（9 测试），
AR-09 由存储合同 owner fence 测试覆盖。

## G. Idempotency

追加/提交/存储三平面幂等与冲突均有可执行反例；同身份异材料 TIV-006/PCV-024，
单用途 TIV-007，存储 IdentityConflict/CasConflict 显式结果。

## H. Recovery Lineage

八态 + 四级证据 + 纯分类器（6 单元）；ACK 丢失仅查询，易失损失不可冒充持久。

## I. Storage Contract

trait 十二能力，内存参考实现 7 测试；能力矩阵仅两类实现，四类耐久性声称全拒。

## J. Fault Injection

32 故障行 ×17 字段、20 威胁行 ×7 字段；确定性枚举注入，无 sleep/线程/杀进程。

## K. Durable Prototype Admission

14 项评审保持 PARTIAL；LOCAL_DURABLE_TEST_ENVIRONMENT_CANDIDATE 含只读环境事实，
候选目录不创建；TIV-034/PCV-030 双守卫。

## L. Release API

release probe 72 → 84 连续负例，verify.sh PASS（错误性质全在白名单）；
新增 `release_p30_surface` 运行时 harness（3 测试）。

## M. Test Gate

第 22 门禁 `transaction-integrity-recovery-closure`：模型错误 0、
oracle 136/136、8 投影字节一致、EXIT=0。

## N. Independent Oracle

`tools/transaction-integrity-recovery-oracle.py`（stdlib，-I 运行）生成 136 案例，
十组 A14/B16/C16/D14/E14/F14/G12/H12/I12/J12；含 12 类篡改负例覆盖映射；
全部 freeze_eligibility=BLOCKED。四类 corpus 篡改测试全失败关闭（TIV-036）。

## O. Compatibility / Readiness

见 `runtime-p30-compatibility-readiness.md`；PCV/TBV 及更早族零重编号，
冻结计数 22/11/13/5 与 ABI 775 不变。

## P. Residual Risks

生产持久原子性、跨进程线性化、真实崩溃重启、加密锚点、外部 exactly-once、
生产权威根仍 BLOCKED；T17 进程内代码执行 undefended。

## Q. Next-phase Inputs

真实后端需机器合同、专用目录与资源预算三项批准；存储合同三类候选仅合同。

## R. Cross-plane / S. Readiness / T. Next steps

七事实平面不变；RELEASE_BLOCKED 保持；后续阶段不得自行打开生产耐久性声明，
进入新工作前保持 RELEASE_BLOCKED 与零提交纪律。

## 量化证据

| 项 | P29 | P30 |
|---|---:|---:|
| 工作区测试通过 | 1860 | 1928（+68：runtime +58、af-spec +10） |
| 结果行 | 223 | 228 |
| spec-check 门禁 | 21 | 22 |
| 独立 oracle 案例 | 128 | 136 |
| release 编译负例 | 72 | 84 |
| 诊断族 | PCV-001..032 | + TIV-001..036 |
| 故障/威胁矩阵 | 28/20 | 32/20 |
