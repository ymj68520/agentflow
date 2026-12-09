# P34 Controlled Crash Recovery / Single-writer Fencing — A–T 阶段报告

> 文档：`phase-spec-p34-controlled-crash-recovery-report.md`
> 状态：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 分支：`linux/linux-primary-migration`　HEAD：`af141eaa3b3c45cb7aad2b683792efc5c79cc327`
> 阶段裁定：**P34_CONTROLLED_CRASH_RECOVERY_VERIFIED**（受控子进程终止 + 协作单写者 + 十阶段崩溃窗口范围；生产级断电/分布式仍 BLOCKED）
> 发布状态：**RELEASE_BLOCKED**

## A. Environment / Git

单 Linux 主机（kernel 7.0.0，ext4），工作区与 `target/` 同设备；rustc/cargo 1.96.1、python3 3.12.3，全程
`--locked --offline -j 1`、`RUST_TEST_THREADS=2`。无 fwq/ssh/双机/提权。
`Cargo.lock` 内容 MD5 `bb48df4897a17ca3d2281e303f6250f0` 与 P29–P33 一致（无新外部依赖）。
终检 porcelain 324 项，逐文件 Manifest 终态 940 路径；聚合 MD5 以 `evidence/p34-logs/17-terminal-manifest.txt`
的终检记录为准（939→940 的一代差异即终端 Manifest 自身入集，详见
`AF-PHASE-P34-FINAL-EVIDENCE-ADDENDUM` §2；散文报告不参与自身哈希）。

## B. Authorization

仅 CONTROLLED_CRASH_EXPERIMENT：在归属沙箱内对**本 run 拥有**的专用子二进制执行受控 `Child::kill`（SIGKILL）、
fresh-process 恢复、单写者 acquire/takeover、屏障握手与文件 I/O。真实终止只在门禁专用进程或显式
`AF_P34_ENABLE_CRASH_EXPERIMENT=1` 下运行（只读 env，无 `set_var`，全 crate 无 `unsafe`）。
禁止把 SIGKILL 映射为断电/宿主 fs 崩溃/生产持久性；禁止 umount/remount、填盘、提权、工作区外数据、
生产 Authority/Provider/KMS、git commit/push/merge。

## C. Machine Admission

`evaluate_crash_admission` 九检查（platform_linux、sandbox_root、run_identity_shape、run_identity_unused、
child_executable、experiment_area_owned、same_filesystem、resource_budgets、proc_available）按序留痕，
裁定 Admitted/Partial/Blocked 三态，仅 Admitted 放行终止。预算 64MiB / 128 文件 / 1000 事务，与 P33 上限
逐项相等，轮次上限 64；fail-closed 发射 LCR-001..006，无静默降级。

## D. Sandbox Isolation

门禁沙箱根 `target/p34-gate-sandbox/<run-id>`，owner marker 绑定，canonicalize 防穿越；私有 `ensure_within`
拒绝路径穿越、符号链接与根外候选。`Fixture` 实现 `Drop`（`safe_cleanup` + `remove_dir_all`），
26 门禁与双模式集成测试跑完后沙箱**零残留文件**（实测）。集成测试 `/tmp/af-spec-p34-tamper-*` 唯一命名目录
沿用 P33 篡改测试先例（创建时预清理），与沙箱残留计数相互独立。

## E. Supervision Architecture

`LocalCrashExperimentSupervisor` 持有经校验的 `CrashExperimentRunIdentity`（九私有字段，仅 `new()` 构造），
经 `spawn_writer` / `spawn_writer_reopen` / `spawn_recovery` 拉起 `p34-crash-child` 专用二进制，
`LocalCrashChildHandle` 五字段全私有。生命周期由 `ProcessLifecycleState` 显式迁移；`wait_for_phase`、
`release`、`wait_until_exited`、`terminate_verified`、`collect_result` 构成完整监督闭环，
release crate 无法伪造 run 身份或子句柄（probe 121/122 编译负例）。

## F. Barrier Protocol

`CrashPhase::all()` 固定 15 个屏障（模型 Rule 2 断言数量），行协议仅 READY / PHASE_REACHED / RESULT /
RELEASE 四个令牌；未知令牌 LCR-011、畸形行 LCR-012、屏障不可安装 LCR-013、角色非法 LCR-014。
协议由管道握手驱动，无 sleep、无定时器轮询；`stage_to_barriers()` 把崩溃窗口映射为 9 对屏障名。

## G. Controlled Termination

`terminate_verified` 仅对本监督器拥有且未退出的 child 发信号：非拥有 LCR-008、已退出 LCR-009、
start token 不符 LCR-010。27 个 child_termination 用例在实验模式下真实执行（oracle 的 RUNTIME 子集），
普通模式同批测试诚实断言 NOT_RUN/BLOCKED，不伪造通过。任何把终止证据表述为断电/生产持久性的路径
发射 LCR-044..046 与编译期 `false` 常量双重钉死。

## H. Single Writer / Epoch Fencing

`LocalSingleWriterGuard` 经持久 `writer.lock`（`WriterLockRecord` 校验构造器 + 私有 `persist_lock`）实现
协作式单写者：重入 LCR-031、残留 LCR-032、异 store LCR-034、接管缺确认退出 LCR-037、锁/指针矛盾 LCR-036。
`LocalWriterEpoch(u64)` 私有字段，`next()` 单调；旧纪元提交 LCR-033（CA-08 固定
STALE_WRITER_EPOCH_REJECTED），恢复不重置纪元。保证范围明确为同机协作式（LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED），
同 uid 敌对进程威胁保持开放。

## I. Crash Window Inventory

`crash_window_inventory()` 审计真实 `commit()` 源码得 10 阶段（详见 `p34-crash-window-inventory.md`）：
candidate_encode → temp write → file sync → generation rename → dir sync → pointer write/sync →
pointer rename → final dir sync → ACK。五合同令牌严格区分：原子命名空间替换不蕴含数据/目录项持久性，
仅 ACK 后的完整 sync 序列承载本地提交合同；模型 Rule 5 固定断言 10 行。

## J. Recovery Classifications

`classify_crash_recovery` 纯函数输出九分类：RECOVERED_COMMITTED_LOCAL、PREPARED_NOT_PUBLISHED、
PUBLISHED_ACK_UNKNOWN、SYNC_SEQUENCE_INCOMPLETE、RECOVERY_CORRUPTED、RECOVERY_CONFLICT、RECOVERY_REQUIRED、
HISTORY_UNKNOWN、VOLATILE_CLIENT_ACK_LOST。与 P33 九个 `LocalRecoveryVerdict` 并存不替换；
全事实输入必须得到 RECOVERED_COMMITTED_LOCAL（模型 Rule 3）。

## K. ACK Recovery Matrix

CA-01..08 八场景固定（场景，分类，可选 LCR）三元组：提交前终止→HISTORY_UNKNOWN；孤儿 generation→
PREPARED_NOT_PUBLISHED/LCR-019；sync 未闭→SYNC_SEQUENCE_INCOMPLETE/LCR-020；ACK 未发→
PUBLISHED_ACK_UNKNOWN/LCR-017（仅查询式恢复，禁止自动重投）；ACK 后终止与同材料重投→
RECOVERED_COMMITTED_LOCAL（幂等）；异材料→RECOVERY_CONFLICT；fence 变更→LCR-033。
缺失 ACK 推断为 not-applied 由 LCR-015 专用函数拒绝。

## L. Corruption

恢复路径复用 P33 快照 V0 校验链（magic/version/length/digest/store/fence/stream 链），损坏不进入九分类而走
LCR-023..030：digest LCR-023、magic LCR-024、version LCR-025、length LCR-026、stream 链 LCR-027、
消费索引缺失 LCR-028、幂等冲突 LCR-029、owner fence 不符 LCR-030；指针缺代 LCR-022、修订倒退 LCR-021。
全部 fail-closed，无静默回退旧版本。

## M. Fault / Threat Matrix

`p34_matrix.rs` 内置 48 故障行（F01..F48）与 28 威胁行（T01..T28）；48 个期望诊断与 LCR-001..048
一一对应且全表唯一（测试断言首尾与去重计数）。T28 末行固定治理缓解：四计数 0、LCR-048 钉 RELEASE_BLOCKED。
矩阵是模型 Rule 1 输入，维度/前缀不符即 HistoricalArtifactMutationRejected。

## N. Security

路径/符号链接/owner/预算/越界清理全部 fail-closed（LCR-038..043）；未知 owner 证据保留不删除
（CleanupUnknownEvidencePreserved 有专门测试）。监督器不提供任何铸造 witness/epoch/termination 证据的
外部入口；payload 哈希仍是完整性校验而非签名或外部锚点（DLV-041 边界不变）。全 crate 与探针 crate
零 `unsafe`/`zeroed`，工作区 lint `unsafe_code = "forbid"` 持续有效。

## O. Release API

编译负例 120 → **132**（新增 121..132：6 个 E0616 私有字段 + 6 个 E0603 私有路径/模块/常量），
`tools/release-probe/verify.sh` rc=0：denied crate 107 个错误全部为可见性/类型类，0 个环境类错误
（E0432/can't-find-crate 直接判失败），required codes 齐全。八份 P34 投影保持 INTERNAL_DRAFT，
四状态标记（EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN）、
`ratified: false`、`ratified_decisions: 0`；门禁逐字节比对投影。

## P. Independent Oracle

`tools/local-crash-recovery-oracle.py` 仅标准库、可 `python3 -I` 复跑、从不读取 Rust 输出。
168 例 = 96 RUNTIME + 72 STRUCTURAL（含 27 真实 child_termination），分组 A16 B16 C24 D20 E18 F18
G16 H16 I12 J12，全部 `freeze_eligibility: BLOCKED`。Rust runner 168/168、failed=0；
语料 MD5 `53415e40ab80235904a8058c25345688`，重生成 `cmp` 字节一致。四类篡改负例
（provenance/count/marker/expected）集成测试全部拒绝。

## Q. Test Gate

第 26 门禁 `local-crash-recovery-fencing`：模型校验 0 错误 → 168 oracle（runtime 96 / structural 72 /
termination 27）→ 8 投影字节比对，EXIT=0。`af-spec` 集成测试 `local_crash_recovery.rs` 12 个，
普通模式与实验模式双跑各 12/12 通过；26 个 spec-check 全量重扫全部 EXIT=0，oracle 计数序列 60→168 连续。

## R. Compatibility

LCR-001..048 纯新增诊断族，AUV..OCV/DLV 历史词汇零重编号、零改义；P18–P33 语料/投影/矩阵字节零改写
（P33 160 例门禁无回归、MD5 复核）。冻结面保持：14 digest 域、journal/opcode 22-11-13-5、ABI 775、
Spec 74 / Rules 531（覆盖 530 + 1 刻意未覆盖）；`Cargo.lock` 字节不变、无新外部依赖；治理四计数 0。

## S. Residual Risks

真实断电持久性、进程 abort 原子性、宿主文件系统崩溃恢复、跨进程/分布式线性化、外部 exactly-once、
真实持久后端、同 uid 敌对进程的内核级互斥——全部 UNVERIFIED/BLOCKED。受控 SIGKILL 的本地 ext4 观察
不外推为上述任何保证；投影字节未冻结、wire 布局未规范化，无生产 ACK/witness/admission 构造路径。

## T. Next-phase Inputs

申请真实断电/块设备实验需要独立授权与硬件/VM 边界（当前主机无 sudo/VM）；生产后端准入需要独立的
权威来源、Provider 与 KMS 集成设计。现有单 owner 持久化、V0 快照、指针协议、九分类、单写者纪元与
受控终止 harness 可作为下一阶段的事实基线，但任何新阶段不得复用本阶段的受控终止证据充当断电证据。

## 量化证据（终检）

| 指标 | P33 | P34 |
|---|---:|---:|
| spec-check 门禁 | 25 | 26（全 EXIT=0） |
| 独立 oracle 案例 | 160（77 RUNTIME + 83 STRUCTURAL） | 168（96 RUNTIME + 72 STRUCTURAL，含 27 真实终止） |
| release 编译负例 | 120 | 132（0 环境类错误，全 crate 零 unsafe） |
| af-audit-runtime 测试 | 580 | 608 |
| af-spec 测试 | 535 | 547（崩溃集成 12，双模式各 12/12） |
| 全工作区通过 | 2006（235 result 行） | 2046（239 result 行；0 失败 / 0 忽略，11 doctest） |
| 新增诊断 | DLV-001..048 | LCR-001..048 |
| 故障/威胁矩阵 | 40/24（DLV） | 48/28（LCR，CONTROLLED_CHILD_TERMINATION_OBSERVED） |
| 崩溃窗口/屏障 | — | 10 阶段 / 15 屏障 / CA-01..08 / 九分类 |
| fmt / workspace clippy | exit 0 | exit 0（-D warnings，18 项 P34 lint 已正当修复） |
| release build | exit 0 | exit 0（零警告） |
| 沙箱残留文件 | 0 | 0（target/p34-gate-sandbox 实测） |
| 治理四计数 / 发布 | 0 / RELEASE_BLOCKED | 0 / RELEASE_BLOCKED |
