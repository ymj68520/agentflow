# Phase Spec P39 — Bootstrap Read Consistency / Current-head Recovery Race Closure — Report

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NON_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN /
> RELEASE_BLOCKED / 非生产权威
>
> 授权：AF-PHASE-P39-EXECUTION@1（24 章节）
> 上游阶段：P38 Local Reader/Reclamation Coordination
> 工具链：cargo/rustc 1.96.1 stable，`--locked --offline -j 1`，
> `RUST_TEST_THREADS=2`，`python3 -I`

## A. Environment / Git

| 项 | 值 |
|---|---|
| git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327` |
| branch | linux/linux-primary-migration |
| commit/push/merge | 0；暂存 0 |
| porcelain 非 target 路径 | 393（376 untracked + 17 tracked-modified，后者为基线既有集合） |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（P29..P39 一致，无新依赖） |
| 仓外固定点清单 | `/home/ymj68520/projects/agentflow-p39-terminal-manifest/workspace-manifest-paths.txt`（393 路径） |

## B. Authorization / Scope

P39 把当前头恢复从无锁 `open` 推进到带显式一致性边界的受保护
bootstrap：锁先于指针、只读既有对象锁准入、自包含观察、有界非阻塞
准入、陈旧句柄 disk-head CAS 拒绝。P33..P38 的历史字节合同全部保留；
遗留两个 `open` 符号不改行为，仅在清单中标注 `LEGACY_BOOTSTRAP_ONLY`。

## C. P38 Evidence Reconciliation（补遗复核）

`AF-PHASE-P38-FINAL-EVIDENCE-ADDENDUM@1` 的六项结论在 P39 新鲜执行中
全部保持：30 个专项分发臂 + 1 聚合检查（sweep 从分发表动态枚举）、
四类 oracle 计数互斥、P38 语料再生成字节稳定、治理四计数为零、
HEAD 誊抄错误无历史对象变更、903 包测试基线（本阶段 989）。

## D. Executable GAP Closure（GAP-P39-01..07）

| GAP | 可执行反例 | 关闭证据 |
|---|---|---|
| 01 指针/生成打开竞态 | `gap01` 展示遗留无锁入口在 writer 持锁时仍成功 | 同条件受保护入口 BOV-014 |
| 02 半程 bootstrap 读 | `gap02` | 相位序 + writer 被拒 |
| 03 缺失锁对象 | `gap03` | BOV-009 且 reader 不创建对象 |
| 04 锁路径替换 | `gap04`/`br14` | BOV-010/012 身份漂移检测 |
| 05 陈旧句柄覆盖 | `gap05`/`br10`/`br11` | DTI-017（BOV-041 类），新头完整 |
| 06 只读权限错配 | `gap06`/RO-01..12 | BOV-026/027，无无锁回退 |
| 07 锁升级死锁 | `gap07` | 无 upgrade API，BOV-039 |

## E. Bootstrap Entry Audit（§3 十六字段）

完整审计见
[`P39-BOOTSTRAP-RELEASE-ENTRY-INVENTORY.md`](./P39-BOOTSTRAP-RELEASE-ENTRY-INVENTORY.md)，
覆盖 10 个符号（受保护会话、两个显式版本入口、顶层准入、两个分类器、
两个 reader guard 构造器、两个遗留 `open`、子进程二进制）。决定性
字段全部来自执行：受保护面无锁成功数 0、锁先于指针成功数 0、
无原始 File 逃逸、只读准入有真实 chmod 证据。

## F. P38 Reader Coordination Baseline（回归）

P38 的 reader guard、受保护历史读取、quiescence、GC、容量、回滚、
replay/ACK/V0 合同在 P39 下全部回归通过（`p39_regression` RG-01..12、
`rg08` 直接复跑 P38 分类器）；RQV/HRV/DTI/KLV/DLV 诊断零改号。

## G. Reader/Writer/GC Competition（BR-01..16）

16 个跨进程竞态全部以行协议屏障驱动（无 sleep）：writer/GC 互斥、
双 reader 共存、P38+P39 混合共存、锁替换/快照损坏在锁内失败关闭、
stale-hold 跨进程 CAS、受控 SIGKILL（仅门控环境执行，未授权时诚实跳过）。

## H. V0/V1 Compatibility

V0 头保持 `DURABLE_LEGACY_V0_WITHOUT_INDEX`：无索引、无写句柄、无隐式
迁移；显式版本请求分别返回 BOV-043 / BOV-008。V1 句柄的写权威仍只
来自 kernel writer guard + disk-head CAS。

## I. Read-only Lock Admission（RO-01..12）

`O_RDONLY` + 无 `O_CREAT` 的既有对象共享锁；0400 可读、000 明确
拒绝、reader 不能创建锁、不能提交、不能维护、不能回退无锁读。

## J. Bootstrap / Writer / GC Cross-process

独立 56 个 RUNTIME_PROCESS 场景经 `p39-bootstrap-child`
（11 子命令）与 P38 子进程混合执行，全部进入 208 案独立 oracle；
锁身份 `(dev,inode)` 与 writer 同一对象，跨域 BOV-040。

## K. Bounded Admission / Liveness（LV-01..08）

全部锁尝试 `LOCK_NB`；无阻塞等待、无内部重试循环、无共享→独占升级；
容量压力不诱发强 GC（BOV-051）；无限读者下 writer 进度限制以
BOV-052 诚实标注，不声称公平性。

## L. Recovery / Replay / ACK

同事务同材料重放幂等且零新事实；异材料 DTI-010；ACK UNKNOWN 保持
`HistoryUnknown`（BOV-045，绝不推断 NOT_APPLIED）；五个 §11.2
禁止映射只有拒绝码、无成功生产者（RG-12）。

## M. Residual Risks

- advisory flock 只约束协议跟随者，同 UID 敌对 unlink/recreate 能被
  检测（BOV-010/012）但不能被阻止，需 OS MAC（BOV-053）；
- 生产读线性化、生产权威后端仍 BLOCKED（BOV-054）；
- 块设备断电/宿主 FS 崩溃未授权实验（BOV-055）；
- 无限读者写者饥饿是接受的本地活性限制（BOV-052）。

## N. Bounded Non-blocking Admission

`BootstrapAccessVerdict` 五态（READY/READER_COEXIST/WRITER_ACTIVE/
LOCK_IDENTITY_INVALID/ADMISSION_REJECTED）全部由非阻塞探针产生；
重试是调用方动作（BOV-047），内部无界循环不可达（BOV-049）。

## O. P39 F56/T32 Matrix（§12）

`p39_matrix.rs` 生成 56 故障行（16 字段，与 BOV-001..056 一一对应、
56 个唯一故障 ID、每行有真实测试与证据等级）和 32 威胁行（10 字段，
覆盖 §12 全部命名威胁）。库单测固定维度与映射。

## P. Gate 31 `bootstrap-read-consistency-closure`

三阶段：模型校验 0 错误 → 嵌入式 26 判决（20 RUNTIME + 2
RUNTIME_PROCESS + 3 STRUCTURAL + 1 EVIDENCE，0 失败）→ 8 投影字节
比对 8/8。16 个决定性字段中三个非声称恒 false、
`ack_unknown_inferred_not_applied` 恒 false（负极性断言）、
release 恒 RELEASE_BLOCKED。

## Q. Independent Python Oracle（§14）

`tools/bootstrap-read-consistency-oracle.py`（stdlib，`python3 -I`）：
208 案 = A20 B22 C24 D24 E24 F20 G20 H20 I16 J18；通道互斥
（144 RUNTIME / 56 RUNTIME_PROCESS / 3 STRUCTURAL / 5 EVIDENCE）；
Expected 仅从规范与 BOV 词表派生，不回填 Actual；17 个 §14.4
篡改场景全部 FAIL-CLOSED；重复运行语料字节稳定。

## R. Release Probe / Semantic Coverage

探针 180 → 192（新增 #181..#192：私有构造、私有字段、私有模块、
缺失方法、过度声称）；独立隔离编译 192/192（132 legacy + 12×5 阶段）；
语义覆盖 183 PRIVATE_BOUNDARY_COMPILE_VERIFIED + 8
PUBLIC_API_RUNTIME_GUARD_VERIFIED + 1 ENCAPSULATION_PRIVATE_HELPER。

## S. Engineering Acceptance

| 项 | 结果 |
|---|---|
| fmt | rc=0 |
| workspace clippy -D warnings | rc=0 |
| af-audit-runtime 包测试 | 989 passed / 0 failed（P38 903，+86） |
| doctest | 8/8 |
| 工作区全量测试 | 2427 passed / 0 failed（276 test-result；P38 2341，+86） |
| release build | rc=0 |
| gate sweep | 1 聚合 + 30 专项全 rc=0（动态枚举） |
| 历史语料 MD5 | 四语料 + 八个 P38 投影 + Cargo.lock 逐字节一致 |
| oracle 字节稳定 | PASS |

新增 71 集成测试（7 GAP + 16 BO + 12 RO + 16 BR + 8 LV + 12 RG）+
15 库单测（bov 3、bootstrap 9、matrix 3）= 86 新测试。

## T. Next-phase Inputs / Stop

后续输入（未启动）：OS 强制访问控制评估、生产权威后端与读线性化、
块设备断电实验、分布式协调。本阶段不执行任何 commit/push/merge，
冻结面零回归，`release_readiness = RELEASE_BLOCKED`（BOV-056）。
阶段裁定：

**`P39_LOCAL_BOOTSTRAP_READ_CONSISTENCY_VERIFIED`**

适用范围严格限制为：协作式 Linux 进程、advisory 共享/独占 flock、
只读既有对象锁、锁先于指针的当前头观察、非阻塞有界准入、disk-head
CAS 防陈旧覆盖与受控本地子进程。敌对同 UID 隔离、生产线性化、
断电耐用性仍 UNVERIFIED/BLOCKED，advisory 声称上限不随本裁定扩张。
