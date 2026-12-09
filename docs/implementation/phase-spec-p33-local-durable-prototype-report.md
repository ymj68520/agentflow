# P33 Restricted Local Durable Prototype — A–T 阶段报告

> 文档：`phase-spec-p33-local-durable-prototype-report.md`
> 状态：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 分支：`linux/linux-primary-migration`　HEAD：`af141eaa3b3c45cb7aad2b683792efc5c79cc327`
> 阶段裁定：**P33_RESTRICTED_LOCAL_PROTOTYPE_VERIFIED**（模型 + 受限本地 I/O 范围；生产级崩溃/断电/分布式仍 BLOCKED）
> 发布状态：**RELEASE_BLOCKED**

## A. Environment / Git

单 Linux 主机（kernel 7.0.0，ext4），工作区与 `target/` 同设备；只读采集 free space/inode 充足。无 fwq/ssh/双机。
`Cargo.lock` MD5 `bb48df48…` 与 P29–P32 一致（std-only 编解码，无新依赖）。porcelain 317，逐文件 Manifest 870 路径，聚合 `3725a61d…`。

## B. Authorization

仅 RESTRICTED_LOCAL_FILE_EXPERIMENT：沙箱内 create/write/fsync/rename/read/mkdir 与 22 点确定性故障注入。
禁止断电、kill -9、umount/remount、磁盘填满、提权、工作区外数据、生产 Authority/Provider/KMS。未 commit/push。

## C. Machine Admission

只读环境检查 + `admit()` canonicalize + owner marker；64MiB/4MiB/128 文件/1000 事务/单写者硬上限。
裁定 LOCAL_SANDBOX_ADMITTED，详见 `p33-local-durable-machine-admission.md`。

## D. Sandbox Isolation

`target/p33-local-durable/<run-id>/` 与 gate 沙箱 `target/p33-gate-sandbox/`；`ensure_within` 拒 `..`（DLV-002）、
符号链接（DLV-003）、根外路径（DLV-035）；`safe_cleanup` 逐文件归属校验，无广域递归删除；dl10 验证 foreign owner 拒绝。

## E. Storage Architecture

`LocalFileTransactionStorePrototype` 从 P32 `ProtectedAppendState` 派生快照（INV-P33-01），不重建工作流状态机。
持久化仅限 stream + permit consumption + 幂等索引 + revision；commit fact/witness/admission 保持独立未提升平面，恢复不自动生成。

## F. Snapshot Format

`LocalDurableSnapshotV0`：magic `AFP33LS0`+version 0+store/generation/owner/fence/tx/revision+长度前缀 payload+SHA-256（非 HashV1）。
确定性 u32-be 前缀、BTree 序、无 unsafe/transmute/Debug；长度上界 fail-closed（DLV-011/013/037）。

## G. Commit Protocol

temp 候选→`sync_all`→rename 不可变 generation→目录 sync→pointer 候选→sync→原子 rename→根目录 sync→回执；
不覆盖未知文件（DLV-036），version 不回退（DLV-010），pointer 不指向未验证快照。

## H. Sync / ACK

ACK 仅在全部必要 sync 后返回（INV-P33-02）；六类 ACK stage 可区分；提前 ACK 为 DLV-024；
ACK 丢失（fault 19）保留已提交事实（dl09）。

## I. Recovery

独立 `open` 不依赖旧进程内存；重验 magic/version/length/digest/store identity/fence，stream 哈希链重算、ledger 索引重建。
九类 `LocalRecoveryVerdict` 显式分类，损坏 fail-closed，缺失不等于 NOT_APPLIED（dl02–dl06）。

## J. Restart

新 store 实例 `open` 同一沙箱恢复 committed 状态、generation 与 material 保持（dl02），
证据等级 LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED；这是正常重启，非断电。

## K. Replay / Idempotency

恢复后 ledger 仍强制 permit 单次使用；同材料重投幂等不产生第二条 record（dl07），异材料冲突拒绝（DLV-033/034）；
外部 Provider 保持 UNKNOWN，不随本地恢复重放。

## L. Corruption

payload 翻转→digest 拒绝（DLV-012，dl04）；截断→DLV-013；magic/version 字节翻转→DLV-007/008；
pointer 损坏→DLV-026（dl05）；foreign store→DLV-009（dl06）；无静默回退旧版本。

## M. Fault Injection

22 个 `LocalDurableFaultPoint` 经受控 handle 注入，覆盖 encode/temp/sync/rename/dir-sync/pointer/ACK/recovery（dl08）；
不损坏真实 fs、不 sleep/kill/填盘；证据 DETERMINISTIC_IO_FAULT_VERIFIED。早阶段故障不发布 pointer。

## N. Security

路径/符号链接/owner/预算/越界清理全部 fail-closed；payload 哈希是完整性校验，非签名/外部锚点/抗管理员篡改（DLV-041 边界）；
release probe 109–120 证明编解码/恢复内部类型与重建器对 release crate 不可见（E0603/E0624）。

## O. Release API

编译负例 108 → 120（#109–120 针对私有 snapshot/recovery 模块与 pub(crate) 重建器），verify.sh rc=0；
运行时 harness `local_durable_prototype.rs` 12 个真实文件 I/O 测试。

## P. Independent Oracle

`tools/local-durable-prototype-oracle.py`，stdlib、`python3 -I`、不读 Rust；160 case（A16 B16 C20 D20 E20 F18 G16 H14 I10 J10），
77 RUNTIME（≥64 目标，真实沙箱执行）+ 83 STRUCTURAL，12 类篡改负例，全 BLOCKED，MD5 `d0093897…`。
Rust runner 160/160；期望按 §16.3 对齐真实发射码（如 magic 偏移考虑长度前缀）。

## Q. Test Gate

第 25 门禁 `local-durable-prototype-closure`：模型校验（含矩阵 40/24、九 verdict、预算、冻结面）→160 oracle→8 投影字节比对，
EXIT=0；af-spec 集成测试 10 个（5 类 provenance/count/marker/expected 篡改）。

## R. Compatibility

DLV-001..048 纯新增；AUV..OCV 历史诊断零重编号；P18–P32 corpus/projection 字节零改写（MD5 核对）；
Cargo.lock 字节一致；25/25 门禁 EXIT=0；治理四计数 0。

## S. Residual Risks

power-loss durability、process-abort 原子性、文件系统损坏恢复、跨进程/分布式线性化、外部 exactly-once、真实持久后端
全部 UNVERIFIED/BLOCKED；本地 ext4 观察不外推为这些保证。

## T. Next-phase Inputs

已具备申请“真实 crash/restart 受控实验”的基础（单 owner 持久化 + 版本快照 + 指针协议 + 损坏 fail-closed 已就位），
但断电/强杀/块设备实验与生产后端准入需独立授权；本阶段不进入 P34。

## 量化证据（终检）

| 指标 | P32 | P33 |
|---|---:|---:|
| spec-check 门禁 | 24 | 25（全 EXIT=0） |
| 独立 oracle 案例 | 152 | 160（77 RUNTIME + 83 STRUCTURAL） |
| release 编译负例 | 108 | 120 |
| af-audit-runtime 测试 | 566 | 580 |
| af-spec 测试 | 525 | 535 |
| 全工作区通过 | 1982 | 2006（0 失败 / 0 忽略，235 result 行） |
| 新增诊断 | LSV-001..040 | DLV-001..048 |
| 故障/威胁矩阵 | 40/24 | 40/24（DLV，LOCAL_FILE_IO_OBSERVED） |
| fmt / workspace clippy | exit 0 | exit 0（-D warnings） |
| release build | exit 0 | exit 0 |
| 沙箱残留文件 | — | 0（全部归属清理） |
