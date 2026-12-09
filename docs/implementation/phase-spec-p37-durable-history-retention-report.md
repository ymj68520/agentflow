# Phase Spec P37 — Bounded Durable History Retention, Safe Reclamation & Rollback Evidence — Report

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED / freeze_eligibility=BLOCKED / ratified=false
>
> 授权：AF-PHASE-P37-EXECUTION@1；上游裁定：`P36_LOCAL_DURABLE_TRANSACTION_IDENTITY_VERIFIED`
> （P36 终态 manifest `docs/implementation/evidence/p36-logs/25-terminal-manifest.txt`）。
> 全部数字来自本机实测；未连接 fwq，无生产 ACK/witness/admission，无新外部依赖。

## A. Environment / Git

| 项 | 值 |
|---|---|
| git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327`（零 commit/push/merge，暂存区 0） |
| branch | linux/linux-primary-migration |
| 工具链 | cargo/rustc 1.96.1（stable），python3 3.12.3，`--locked --offline -j 1`，RUST_TEST_THREADS=2 |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（与 P29..P36 相同，无新依赖） |
| 沙箱根 | `target/p37-history`、`target/p37-gate-sandbox`、`target/p37-oracle-sandbox`（均 gitignored） |
| 工作区路径 | porcelain 见终态 manifest；无 `target/` 泄漏 |

## B. Authorization / Scope

P37 授权范围严格限定为本地文件引用审计、Retention Root Set、安全 generation 回收、
回放保持压缩、容量失败关闭、维护故障注入、回滚证据边界与治理非声称。未授权项保持：
生产 durable backend、fwq 连接、真实断电/块设备实验、隐式 V0 迁移、外部 exactly-once、
wire/ABI 变更。维护引擎 `LocalHistoryMaintenance` 与提交路径共享同一内核锁边界，
不产生任何业务提交事实（INV-P37-04）。

## C. P36 Evidence Reconciliation

P36 基线（`p37-logs/02-workspace-test.log` 开工基线）：2173 测试 0 失败、28 门禁 rc=0、
156 探针 0 环境错误、P36 oracle 184 案 failed=0、四份历史语料 MD5 不变。
P36 终态报告中的 HEAD 誊抄异写（5 类、27 处文档位置）已在
`AF-PHASE-P36-FINAL-EVIDENCE-ADDENDUM@1` 登记，本阶段不回写历史文件；P37 自身产物中的
HEAD 字符串全部经 `git rev-parse` 现场核对（见 EA-01 补遗）。

## D. File Reference / Retention Root Audit（§4）

`inspect_inventory` 输出 13 类 `SandboxFileClass` 与 13 字段 `FileReferenceRecord`
（清单：`P37-DURABLE-FILE-REFERENCE-INVENTORY.md`）。引用图从 commit.pointer 出发，
锁/标记/临时候选/读者钉选/未知文件全部进入 `DurableRetentionRootSet`。
RT-01..RT-08 与 gate R-01..R-03 实测：当前 generation 恒不可回收（HRV-009）、
读者钉选 HRV-012、未知文件 HRV-001、外存/外owner HRV-002/003、pending 临时 HRV-014、
陈旧计划 HRV-011、外 guard KLV-018。反例 UGC-01 证明绕过引擎直接删除头代会使恢复返回
`DURABLE_CORRUPTED`。

## E. Retention Root Set & Eligibility（§5）

十谓词资格证明（`evaluate_eligibility`）全部以真实 fs 状态执行：store 身份、文件所有权、
写者锁、磁盘头校验、非当前 generation、非读者钉选、头代自洽、逻辑历史继承、无 pending
事务、无外 run 所有权。历史 generation 只有在头索引已继承其全部事务条目、回执身份与
record/permit/operation 身份时才合格（`head_inherits_historical_index`，HRV-018 兜底）。
计划在锁内完成第一次磁盘头确认，执行前完成第二次确认并钉住索引摘要。

## F. Generation Cleanup（§6）

GC-01..GC-08 执行真实 `unlink`：多代际一次回收、部分失败分类（MAINTENANCE_PARTIAL）、
重复维护幂等（已删路径跳过而非报错）、目录同步故障失败关闭、ACK 丢失保持可重跑完成态、
受控终止后新进程接管收敛、回收后 reopen 为 `DURABLE_COMMITTED_V1` 且索引/代际/修订不变。
指针、头快照、锁、owner 标记、tmp 候选与未知文件在全部测试中零变更。

## G. Replay-preserving Compaction（§7）

物理压缩（删除已证明继承的历史文件）与逻辑压缩（重编码历史）显式分离。当前 V1 帧无需
逻辑重写；索引裁剪（HRV-017）、permit 历史裁剪（HRV-019）、回执裁剪（HRV-020）、
概率去重（HRV-022）、计数器替代（HRV-023）均无可达 API，矩阵诚实标 STRUCTURAL。
实测结构发现：索引帧 1 MiB 子上限 `MAX_INDEX_BYTES` 先于名义 4 MiB 快照上限绑定，
单 run 物理可达快照天花板约 3 MiB（CP-03），该约束已写入容量文档与 F 矩阵。

## H. Capacity / Budget（§8）

硬上限零扩张：64 MiB 沙箱、4 MiB 快照、128 文件、1000 事务。`observe_counters`
真实遍历沙箱，`evaluate_commit_capacity` 纯预检返回 HRV-025..028；预算压力且无可回收候选
返回 HRV-032；“耗尽即删历史”的禁止路径恒为 HRV-030。CP-02 实测 129 次提交被 DLV-039
拒绝且指针冻结；1000 事务与 64 MiB 因 128 文件预算先绑定，由纯评估器补证（IN_MEMORY_RUNTIME）。
拒绝发生在任何指针/事实/permit 变更之前（CP-08 零增长）。

## I. Maintenance Fault Injection（§11）

`MaintenanceFaultPoint` 20 点，`code()` 映射 HRV-049..053 族，运行时语义码单独断言
（如 PointerRevalidationFailure 实际发 HRV-011、部分恢复发 HRV-038）。MF-01..MF-20
覆盖计划/枚举/重校验/删除/同步/ACK 全阶段，故障不触碰真实 fs；未知文件、外 owner、
读者引用、索引损坏、容量耗尽五个自然条件以真实沙箱状态触发。维护四态
NOT_STARTED/PARTIAL/COMPLETED/OUTCOME_UNKNOWN 由 `classify_outcome` 对真实磁盘证据分类。

## J. Capacity / Reopen / Replay / ACK after Reclamation（§9）

回收后（只剩头 V1 快照）：同身份同材料重放返回 `IDEMPOTENT_REPLAY` 且回执身份不变（RP-01）；
异材料仍 DTI-010（RP-02）；跨事务 permit 复用仍 DTI-012（RP-03）；历史回执全部 Found（RP-04）；
未知身份恒 HistoryUnknown，绝不推断 NOT_APPLIED（RP-05）；损坏/篡改头失败关闭（RP-06/07）；
V0 仓拒绝维护且不升级（RP-08，HRV-004）。GC-08 证明 reopen 后 generation/revision/索引条数
与回收前一致。

## K. Maintenance Outcome vs Business Commit（§9.4）

维护结果与业务提交状态严格分离：维护只 unlink 合格历史文件，从不创建/修改事务事实。
UGC-04 实测维护前后 indexed_transactions、generation 完全相同；HRV-040
（MaintenanceInterferedWithBusinessCommit）保持不可达结构码。业务 ACK 与维护 ACK
（MAINTENANCE_ACK_RETURNED / MAINTENANCE_ACK_LOST）为独立词表。

## L. Rollback Evidence Boundary（§10）

四概念分离并由 `evaluate_continuity` 落地：VALID_BYTES（摘要通过）、
VALID_TRANSACTION_HISTORY（索引覆盖预期事实）、CURRENT_AUTHORITATIVE_HEAD（指针当前命名）、
ROLLBACK_DETECTABLE_WITH_AVAILABLE_EVIDENCE（存在矛盾高水位）。RB-01..RB-12 覆盖损坏、
指针悬空、本地观察回退（HRV-041）、等代际不完整历史（模块内单测）、双平面回滚、
外存身份、重放分类、证据不足与健康连续性。RB-05/RB-07 诚实裁定：无独立信任根时完整自洽
替换 `COMPLETE_STORE_REPLACEMENT_UNDETECTABLE`（HRV-045）。三个禁止声称令牌
（HOSTILE_ROLLBACK_PROTECTION_VERIFIED / CRYPTOGRAPHIC_AUTHENTICITY_VERIFIED /
PRODUCTION_ANTI_ROLLBACK_VERIFIED）无生产者（RB-10）。

## M. Residual Risks

同 UID 敌对写者可绕过 flock 直接改写沙箱（T24，需 OS 强制访问控制）；完整本地存储替换
无独立信任根不可检测（HRV-045）；真实断电/宿主崩溃未实验（POWER_LOSS_DURABILITY_UNVERIFIED）；
生产 durable backend/权威/外部 EOS 全 BLOCKED；无 OS 级读者注册表，读者保护依赖显式 pin；
1 MiB 索引子上限使单快照物理天花板约 3 MiB。

## N. P37 Fault / Threat Matrix（§13）

`p37_matrix.rs` 输出 56 故障行（P37-F01..F56 与 HRV-001..056 一一对应，16 字段）与
32 威胁行（P37-T01..T32，10 字段），每行带 actual_test、oracle 组、evidence_level 与
remaining_blocker。不可诚实执行的条件（索引裁剪、概率去重、计数器历史、生产声明）标
STRUCTURAL_VERIFIED 并附 blocker。矩阵维度单测：56 唯一故障 ID/诊断、32 唯一威胁 ID。

## O. Independent 192-case Oracle（§15）

`tools/durable-history-retention-oracle.py`（stdlib，`python3 -I`）独立从 INV-P37 与
阶段指令派生 Expected，Actual 来自四条独立通道：新鲜 cargo test、gate oracle-actual
导出（独立二进制）、40 个 p36-tx-child/p37-gc-child 跨进程场景、独立 JSON 工件。
分类：RUNTIME 138（≥128）、RUNTIME_PROCESS 36（≥36）、STRUCTURAL 4、EVIDENCE 14，
failed=0；16 篡改场景全部 FAIL-CLOSED（tamper_self_check=PASS）。自举依赖（oracle 报告与
gate E-04 自引用）采用先写后读回复验的两阶段处理，最终 192 行全部对照真实字节评估。

## P. Gate 29 `durable-history-retention-closure`（§14）

三阶段：模型合同 0 错误；嵌入式 33 判定（20 RUNTIME + 1 RUNTIME_PROCESS + 8 STRUCTURAL +
4 EVIDENCE）failed=0；8 份 draft 投影逐字节比对 8/8。14 个决定性机器字段全部由执行判定
归约：current_generation_reclaimable=false、root set/guard/双确认=true、不安全裁剪=0、
GC 后重复事实=0、冲突成功=0、ACK 误推断=false、容量失败关闭=true、部分维护恢复=true、
三非声称=false、RELEASE_BLOCKED。29 门禁 sweep 22/22 rc=0（SWEEP_FAIL=0）。

## Q. Release API Probe（§16）

新增 denied 探针 #157..#168：私有 retention/reclamation/capacity/rollback 模块（E0603）、
私有资格/清单/报告/证据字段（E0616）、不存在的无守卫删除与生产声明方法（E0599）。
独立验证 168/168（0 失败、0 环境错误），语义映射 PRIVATE 159 / RUNTIME_GUARD 8 /
ENCAPSULATION 1；verify.sh 整仓 PASS；两脚本 self-check PASS。探针计数常量 156→168，
新增 p37_probe_count=12。

## R. Historical Compatibility

AFP33LS0/AFP36LS1 双 magic 与编解码器字节零改写；V0 仓经遗留入口可读，V1 维护拒绝 V0 头
（RP-08），无隐式迁移代码路径。P18–P36 投影/门禁/语料在本阶段后字节不变（终态复验）；
22 journal events / 13 opcodes / 5 decisions / 11 commands / 14 digest domains /
ABI 775 / Spec 74 / Rules 531 全部保持；P17 编译器补丁 applied=false。

## S. Engineering Acceptance

`cargo fmt --check` 0 diff；workspace clippy `-D warnings` 0 警告；工作区测试
2246 passed / 0 failed（af-audit-runtime 808，af-spec 547，doctest 8+0，其余下游 crate 891）；
release build 0 警告；Cargo.lock MD5 不变。证据等级按 §20.3
十类词表诚实标注，STRUCTURAL 与实测不混称。

## T. Next-phase Inputs / Stop

1. 生产 durable backend 仍需独立授权阶段；
2. 同 UID 敌对防护需要 OS 强制访问控制（MAC/capability）；
3. 独立信任根（签名锚/KMS/外部见证）才能把回滚检测提升为抗敌对声称；
4. 块设备/断电持久性需要独立实验阶段；
5. 外部 exactly-once 与生产抗回滚保持 BLOCKED；
6. V0 历史事务在结构上不可证明，禁止未来隐式升级。

### 阶段裁定

**`P37_LOCAL_DURABLE_HISTORY_RECLAMATION_VERIFIED`** — 仅覆盖协作式 Linux 进程、
advisory flock、受控本地沙箱内的安全物理回收、回收后重放保持、容量失败关闭与本地回滚
证据边界。同 UID 敌对防护、真实断电、宿主文件系统崩溃、生产持久后端、外部 exactly-once、
生产级抗回滚仍 UNVERIFIED/BLOCKED；advisory 与本地观察的声明上限不随本裁定扩张。
