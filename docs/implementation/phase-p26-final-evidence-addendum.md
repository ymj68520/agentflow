# P26 最终证据补遗（P27 开工前复核）

> **文档编号**：AF-PHASE-P26-FINAL-EVIDENCE-ADDENDUM@1
> **日期**：2026-11-09
> **触发依据**：P27 规范 §2.2 — 重新计算完整终态值，不根据摘要前缀补造 MD5
> **纪律**：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN；零 commit/push/merge

## 1. 复核方法

两机独立执行同一只读复核链，不引用 P26 报告中的前缀值倒推：

1. `git rev-parse HEAD` / `git rev-parse --abbrev-ref HEAD`；
2. `git status --porcelain --untracked-files=all` 全量计数；
3. `python3 -I tools/workspace-manifest-md5.py` 重新聚合；
4. `md5sum Cargo.lock`；
5. 四个历史 Python oracle 以 `python3 -I` 独立再生成并比对 corpus MD5；
6. 18 个 spec-check 门禁、全量工作区测试、release probe、fmt 复跑。

## 2. 两机复核结果（2026-11-09 实测）

| 项目 | 本地（rustc 1.96.1） | fwq（rustc 1.91.1） |
|---|---|---|
| Branch | `linux/linux-primary-migration` | 相同 |
| HEAD（完整 40 位） | `af141eaa3b3c45cb7aad2b683792efc5c79cc327` | 相同 |
| porcelain 行数（`-uall`） | 577 | 577 |
| tracked modified | 17 | 17 |
| untracked | 560 | 560 |
| manifest total_paths | 577 | 577 |
| **manifest 聚合 MD5（完整）** | **`4736ed9efbac4be8c2e4539686eda709`** | **相同** |
| Cargo.lock MD5（完整） | `bb48df4897a17ca3d2281e303f6250f0` | 相同 |
| 全量测试 | 1712 passed / 0 failed / 0 ignored | 同（P26 终态记录） |
| 测试结果行 | 204 | 204 |
| spec-check | 18/18 EXIT=0 | 18/18 EXIT=0（P26 终态记录） |
| release probe | PASS（36 编译负例，8 类显式错误码） | PASS（P26 终态记录） |
| `cargo fmt --all -- --check` | FMT_OK | FMT_OK（P26 终态记录） |
| doctest compile_fail 栅栏 | 8 | 8 |

## 3. 历史 Oracle Corpus 独立再生成 MD5

| 阶段 | corpus 路径 | 再生成 MD5 | 与冻结记录 |
|---|---|---|---|
| P23 | `runtime-store-authority-durable-preflight/store-authority-durable-decision-oracle.json` | `a83a56ce1fea3cc01d2a9303300e9fd3` | 一致 |
| P24 | `runtime-authority-enforcement-transaction/authority-enforcement-transaction-oracle.json` | `ca8537c467e28ce6550ca7027cc434b5` | 一致 |
| P25 | `runtime-authority-freshness-repair-transaction/authority-freshness-repair-transaction-oracle.json` | `9a3382e86a22ebe200b36a5681909300` | 一致 |
| P26 | `runtime-execution-security-closure/execution-security-closure-oracle.json` | `89d8ed868593f34e2b97325c2e9f3113` | 一致 |

再生成只覆盖各脚本自身输出文件；P18–P22 历史投影与 golden 未触碰。

## 4. 与 P26 报告叙事数字的差异说明（不回改原文）

1. **Porcelain 578 与 577 的叙事差异**：P26 报告正文与 P27 规范 §2.1 记为 "Porcelain 578"，但两机可复现的 `git status --porcelain --untracked-files=all` 行数为 **577 = 17 tracked modified + 560 untracked**，manifest 脚本 `total_paths` 同为 577。578 无法由当前仓库状态复现，判定为历史叙事计数偏差（可能把目录级 `??` 汇总行与 `-uall` 文件行混用）。**内容一致性以聚合 MD5 `4736ed9e…` 为准：两机该值与 P26 最终交付记录逐字符相同，证明工作区字节内容自 P26 终态以来零变化。**
2. **中间摘要 `59f58065892d5e732addab082055f46a`**：P26 附录 U.2 将其标为中间清单摘要；本次复核确认最终交付聚合值为 `4736ed9efbac4be8c2e4539686eda709`，与 P26 收尾记录一致。中间值对应的历史工作区状态不再复现，按既有纪律不回改、不推断，仅在此登记。
3. P24 补遗中 "不同文件数相同 MD5" 的 `98591349…` 异常继续保持
   `HISTORICAL_EVIDENCE_UNVERIFIABLE`（见 `phase-p25-final-evidence-reconciliation.md`）。

## 5. fwq 存储环境复核（P27 §2.3）

| 检查项 | 实测 |
|---|---|
| 根盘挂载 | `/dev/sda2 on / type ext4 (rw,relatime)` — 当前 rw |
| 普通写入 | touch/rm 探针成功（WRITE_OK） |
| 可用容量 | 519 GiB 可用（42% 已用） |
| inode | 58,293,515 空闲（7% 已用） |
| `/dev/shm` | 16 GiB，占用 1.1 MiB，无 P25 tmpfs 遗留 |
| cargo 遗留进程 | 无（pgrep 仅命中自身命令行） |
| 项目 CARGO_HOME | `~/projects/agent-r5g2-linux-validation/cache/cargo-linux-primary-v1`（offline vendor 完整） |
| target | `workspace/target`（18 GiB，原盘） |
| TMPDIR | 未设置（走系统默认 `/tmp`，当前 rw） |

**环境风险登记（不解除）**：P25 期间 ext4 `emergency_ro` 是真实历史故障。当前 rw 只证明此刻可读写，**不构成未来 Durable Crash/Restart 实验的磁盘可靠性证据**。P27 不执行 fsck/remount/压力实验；受限持久化原型仍需独立环境审批（见 durable 准入评审）。

## 6. 冻结面终检

- RATIFIED / FIELD_CLOSED / MACHINE_REGISTERED / CONFORMANCE_FROZEN 计数：0/0/0/0；
- 22 journal events / 11 commands / 13 opcodes / 5 decisions / 14 HashV1 domains / ABI 775：不变；
- P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied = false`：保持；
- Journal/Reducer/P3 生产算法、Analysis8、portable golden：零修改；
- 发布状态：`RELEASE_BLOCKED`；
- 本次复核全程零 commit/push/merge，HEAD 未移动。
