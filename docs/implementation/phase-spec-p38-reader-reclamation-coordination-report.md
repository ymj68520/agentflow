# Phase Spec P38 — Cross-process Reader Quiescence, Race-safe Generation Reclamation & Rollback Evidence — Report

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NON-WIRE / NOT-GOLDEN-FROZEN / RELEASE_BLOCKED
> 授权：AF-PHASE-P38-EXECUTION@1
> 上游裁定：`P37_LOCAL_DURABLE_HISTORY_RECLAMATION_VERIFIED`
> 工具链：cargo/rustc 1.96.1（`--locked --offline -j 1`），RUST_TEST_THREADS=2，python3 -I

## A. Environment / Git

| 项 | 值 |
|---|---|
| git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c7925c27`（零 commit/push/merge） |
| branch | linux/linux-primary-migration |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（无新外部依赖） |
| 沙箱根 | `target/p38-history`、`target/p38-gate-sandbox`、`target/p38-oracle-sandbox`（均 gitignored） |
| 新增二进制 | `p38-reader-child`（第九个受控子进程，无生产面） |

## B. Authorization / Scope

严格按 §23 执行顺序推进：先建立可执行竞态反例与共享读者锁，再接线维护静止性，
最后门控与独立 oracle。授权实验仅限协作式 Linux 进程、advisory flock、
受控本地沙箱与受控 SIGKILL；未做块设备/断电/挂载实验，未接网络/租约。

## C. P37 Evidence Reconciliation

P37 开工基线复验：工作区 2246 测试 0 失败，fmt/clippy/release/spec-check 全 rc=0，
历史六语料 MD5 与 P37 基线逐字节一致（见 `18-historical-corpus-md5.txt`）。
P37 终态证据补遗见 `AF-PHASE-P37-FINAL-EVIDENCE-ADDENDUM@1.md`，
其中 EA-01 厘清“29 门 sweep 实为 22 入口”的历史口径，P38 以 31 入口全量 sweep 纠正。

## D. Reader Surface Audit（§3）

Release 可达读取面审计结论固化在 `P38-READER-RELEASE-ENTRY-INVENTORY.md`：
GAP-P38-01..07 全部由 SUSPECTED 转为 CLOSED。唯一可按 generation 打开
`generations/gen-N.snap` 的 Release 符号是 `VerifiedLocalReadSession::read_generation`，
其在触碰任何存储路径前先持有共享 flock；门 30 决定性字段
`unprotected_release_reader_success_entries = 0`。

## E. Reader Guard & Unified Identity（§4）

`kernel_reader::LocalKernelReaderGuard` 以 `try_lock_shared` 在与 writer 相同的
稳定 `writer.lock` 上取 LOCK_SH，取锁后立即以持有描述符 fstat 的 `(dev,inode)`
与路径 stat 双校验。reader/writer 身份分裂由 RQV-014/031 拒绝（RD-16、RQ-05）。
std 拒绝只读+O_CREAT，故描述符以 O_RDWR 打开但读者只取共享锁、绝不写入。

## F. Protected Read Session（§5）

`VerifiedLocalReadSession` 拥有 guard 全程；九相位令牌记录
AFTER_SHARED_LOCK 先于 AFTER_POINTER_READ（RD-11）。缺失 generation 显式
RQV-022 无回退（RD-14）；损坏帧 RQV-020/021 失败关闭（RD-13）；
`attempt_unprotected_read` 恒返回 RQV-008（RD-01）。`VerifiedGenerationHandle`
只暴露不可变解码值，无 `std::fs::File` 逃逸。

## G. Maintenance Quiescence（§6）

`prove_reader_quiescence` 输出六谓词证据并在 plan/execute 双边界重新取证；
`LocalHistoryMaintenance` 新增 `quiescence_evidence` 访问器。空 pin 集不再能
证明静止（RQ-06，RQV-029）；非阻塞 `classify_maintenance_access` 区分
READER_ACTIVE/WRITER_ACTIVE/LOCK_IDENTITY_INVALID/QUIESCENT。
P37 十谓词资格与双次磁盘头确认（HRV-011）原样保留。

## H. Reader/Writer/GC Cross-process（§7）

新增 `p38-reader-child` 行协议（shared-hold/probe、exclusive-probe、classify、
head、read-gen、query、gc、dup-hold、continuity），stdin/stdout 即确定性屏障，
无 sleep。16 个 XP 场景覆盖双读者、读写互斥、部分释放、跨域独立、GC 阻塞后准入、
GC 后 head/query、SIGKILL 与 dup 描述符。

## I. Reader Termination & FD Lifetime（§8）

RL-01..RL-08：Drop/显式释放/正常退出/SIGKILL/dup/跨 guard/崩溃后再准入/中断读取。
SIGKILL 用例在 `AF_P34_ENABLE_CRASH_EXPERIMENT=1` 下真实执行（signal=9 已断言），
无门控时诚实跳过；dup 验证 open file description 语义（RQV-035）。
SIGKILL 严格标注为进程生命周期证据，非断电证据。

## J. Open/Unlink Races（§9）

FU-01..FU-08 独立区分三情形：路径未开即删（显式 not-found）、受保护读取全程持锁、
unlink 后 held FD 可读但路径不可达且永不呈现为当前权威（RQV-051/052）。
帧的 4 字节长度前缀+magic 结构由测试固定。

## K. Capacity Under Readers（§10）

RC-01..RC-12：读者持锁近 128 文件预算时 GC 仅延迟不强删（RQV-044/046）；
1 MiB 索引子上限独立于锁状态（RC-07）；等待策略全部非阻塞、结果确定（RC-12）；
长读者持有绝不被强杀（RC-11）。P37 硬预算零改动。

## L. Recovery / Replay（§11）

RR-01..RR-09：读者阻塞后完成的 GC 仍保持同 Tx 同材料幂等、异材料 DTI-010、
ACK UNKNOWN 不推断 NOT_APPLIED、V0 不隐式升级、读取不产生业务事实。
§11.2 五条禁止映射无生产者。

## M. Residual Risks

同 UID 敌对代码可无视协议直接改写沙箱（需 OS MAC）；无限读者下 writer 饥饿是
接受的本地活性限制；受控 SIGKILL 不覆盖断电/宿主崩溃；无分布式租约；
生产权威/线性化仍 BLOCKED。

## N. F56 / T32 Matrix（§13）

`p38_matrix.rs` 以 RQV-001..056 1:1 生成 56 故障行（16 字段）与 32 威胁行
（10 字段），三维度单测固定。RRV 前缀被 af-spec 占用，按 §12 规则替换为
**RQV**，替换说明固化于 `substituted_prefix_note` 与门 30 模型校验。

## O. Independent 200-case Oracle（§15）

`tools/reader-reclamation-coordination-oracle.py`（stdlib，python3 -I）：
200 案（A20 B20 C22 D22 E20 F20 G20 H18 I18 J20），RUNTIME 138（≥136）、
RUNTIME_PROCESS 54 通道发现（≥48）、STRUCTURAL 1、EVIDENCE 7，failed=0，
16 篡改自校验全 FAIL-CLOSED。Expected 仅由 INV-P38 与规范派生，不读 Rust 裁定。

## P. Gate 30 `reader-reclamation-coordination-closure`（§14）

模型 0 错误；嵌入式 26 判定（19 RUNTIME + 1 RUNTIME_PROCESS + 4 STRUCTURAL +
2 EVIDENCE）全过；14 个 §14.2 决定性字段由执行判定归约，三非声称常量为 false，
release_readiness=RELEASE_BLOCKED；8 投影逐字节比对 8/8。

## Q. Release API Probe（§16）

denied crate 新增 #169..#180（私有字段 E0616、私有模块 E0603、缺失方法 E0599）。
`verify-independent.py` 与 `semantic-coverage.py` 计数升至 180：
180/180 独立验证、0 失败、0 环境错误；verify.sh PASS。

## R. Historical Compatibility

HRV/DTI/KLV/DLV/LCR 等既有诊断零重编号；22 journal events、13 opcodes、
5 decisions、11 commands、14 digest domains、Spec 74、Rules 531、ABI 775 不变；
P18..P37 oracle/投影字节不变（六语料 MD5 一致）；P17 编译器补丁仍 applied=false。

## S. Engineering Acceptance

| 项 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | rc=0 |
| workspace clippy `-D warnings` | rc=0 |
| af-audit-runtime 测试 | 902 passed / 0 failed（P37 为 808，新增 94） |
| 工作区全量测试 | 2341 passed / 0 failed（269 个 test-result 行，较 P37 的 2246 新增 95），rc=0 |
| doctests | 8/8（`16-runtime-doctests.log`） |
| release 构建 | rc=0 |
| 30-gate sweep | 1 check + 29 gates 全 rc=0（31 入口） |
| 200-case oracle | failed=0，tamper 16/16 PASS |
| release probes | 180/180 |
| Cargo.lock | MD5 不变 |

## T. Next-phase Inputs / Stop

### T.1 阶段裁定

**`P38_LOCAL_READER_RECLAMATION_COORDINATION_VERIFIED`**

适用范围严格限定为：协作式 Linux 进程、同一稳定 `writer.lock` 上的
advisory 共享/独占 flock、RAII 读者生命周期、内核证据证明的读者静止、
非阻塞延迟与容量失败关闭、受控 SIGKILL 锁释放（门控于
`AF_P34_ENABLE_CRASH_EXPERIMENT=1`）、重放/ACK/V0 语义保持、
180 编译探针、200 独立 oracle 案例与 31 入口全量门控 sweep。

### T.2 闭包条件核对（§22.1 十六项）

1. Release 读取面审计完成且无受保护无守卫成功入口（字段=0）；2. 共享读者守卫
真实存在且经 RD/XP 执行；3. 读者/写者同一 `(dev,inode)` 锁身份；4. 守卫生命周期
覆盖完整受保护读取；5. 活跃读者独占拒绝经 RQ/XP 执行；6. 六谓词静止证据经门 30 归约；
7. 无受保护不安全回收成功（=0）；8. 容量压力不绕过读者守卫（false）；9. GC 后重复
事实=0；10. ACK UNKNOWN 保持不推断；11. 受控终止生命周期经 RL-04/RL-07 执行；
12-14. 敌对隔离/断电/生产线性化三非声称恒 false；15. 历史冻结面零回归（六语料 MD5 一致）；
16. RELEASE_BLOCKED 保持。十六项全部成立，无 PARTIAL 条件。

### T.3 停止与后续输入

后续若需同 UID 敌对隔离，输入是 OS 强制访问控制；若需生产线性化，输入是权威持久后端
与正式一致性协议；若需断电持久性，输入是块设备实验授权；若需分布式租约，输入是网络
协议授权。本阶段在此停止，不自动实施 P39，不连接 fwq，不做任何 git commit/push/merge。
