# P33-LOCAL-DURABLE-MACHINE-ADMISSION@1

> INTERNAL DRAFT / NON-NORMATIVE / RESTRICTED_LOCAL_FILE_EXPERIMENT
> 对应 AF-PHASE-P33-EXECUTION@1 §3.5。所有事实来自只读环境检查与代码常量，未做任何破坏性操作。

## 1. 环境事实（只读采集）

| 字段 | 实测值 |
|---|---|
| workspace | `/home/ymj68520/projects/agentflow` |
| kernel | `7.0.0-31-generic`（Linux 5/6/7 语义，非系统名推断 fs 能力） |
| filesystem | ext4（`df -T .`） |
| mount source/device | workspace 与 `target/` 同一设备（`df -P` 去重后 1 个设备），满足 temp 与目标同文件系统的 rename 前提 |
| free space | ≈ 684,811,612 KB（远超 64 MiB 沙箱预算） |
| free inodes | ≈ 59,312,380（远超 128 文件预算） |
| 权限 | 当前用户对 `target/` 可读写执行；不使用 sudo/管理员 |
| target 目录 | `<workspace>/target`（受控构建/实验区） |

## 2. 沙箱根与隔离

- 单测沙箱：`target/p33-local-durable/<run-id>/`，每 run 唯一且不复用历史数据。
- 门禁 oracle 沙箱：`target/p33-gate-sandbox/<hash>/`，每次 run 独立、`Drop` 时按归属清理。
- 不位于源码、配置、历史证据（`docs/implementation/evidence`）或草稿目录；不使用 `/tmp` 作为可追溯证据来源。
- `LocalFileTransactionStorePrototype::admit` 对根做 `canonicalize`，写入 owner marker（`p33.owner`）；
  `ensure_within` 拒绝 `..` 穿越（DLV-002）、符号链接（DLV-003）与根外路径（DLV-035）。

## 3. 资源硬上限（spec §3.3，代码常量）

| 项 | 上限 | 代码位置 |
|---|---:|---|
| 单运行沙箱总占用 | 64 MiB（`MAX_SANDBOX_BYTES`） | `durable/store.rs` |
| 单 Snapshot | 4 MiB（`MAX_SNAPSHOT_PAYLOAD/BYTES`） | `durable/snapshot.rs` |
| 单运行文件数 | 128（`MAX_FILES_PER_RUN`） | `durable/store.rs` |
| 写事务数 | 1,000（`MAX_WRITE_TRANSACTIONS`） | `durable/store.rs` |
| 并发正式写者 | 1（单写者合同，无协调协议） | store 设计 |
| 对象超预算 | 直接拒绝（DLV-037/038/039/040） | `account_bytes` |

## 4. 允许/禁止边界

- 允许 syscall 类：create、write、fsync（`sync_all`）、rename、read、mkdir，全部限定在沙箱内。
- 允许故障：22 个 `LocalDurableFaultPoint` 确定性枚举注入（受控接口，不破坏真实 fs）。
- 禁止：真实断电、`kill -9`/强杀、umount/remount/改 mount option、磁盘填满/块设备实验、提权、工作区外用户数据、fwq、生产 Authority、外部 Provider、KMS/HSM/Signing。
- 清理：`safe_cleanup` 逐文件校验 containment 与 owner marker，禁止广域递归删除；清理失败保留证据不扩权。

## 5. 准入裁定

```
admission_verdict = LOCAL_SANDBOX_ADMITTED
```

前提满足：同文件系统、容量/inode 充足、目录可归属、单写者可执行、故障模型受控。
P33-B（真实文件读写与恢复实验）据此放行；任一前提失效则降级 `LOCAL_SANDBOX_BLOCKED`，
仅保留模型合同/诊断/证据工作，不通过放宽目录或预算绕过。

## 6. 残留边界（INV-P33-06/07）

本准入仅覆盖正常进程生命周期内的本地 ext4 文件实验；不证明断电、fs 损坏、process abort 原子性或
跨进程线性化。实验后端只承载 TEST_ONLY/LOCAL_PROTOTYPE 状态，不签发生产 ACK/Witness/Admission。
