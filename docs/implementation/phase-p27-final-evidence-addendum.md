# P27 最终证据补遗：双机验收与清单对账

> 文档编号：AF-PHASE-P27-FINAL-EVIDENCE@1
> 日期：2026-11-09
> 纪律：零 commit/push/merge；两机 HEAD 均为 `af141eaa3b3c45cb7aad2b683792efc5c79cc327`。

## 1. 双机工具链与环境

| 项 | 本地（HP Z1 G9） | fwq 验证机 |
|---|---|---|
| rustc | 1.96.1 | 1.91.1（`~/.cargo/bin`，非登录 shell 需显式 PATH） |
| 挂载 | 项目盘可写 | `/dev/sda2` rw，518 GiB 可用，inode 空闲 |
| 历史风险 | — | P25 ext4 `emergency_ro` 保留为 `PrototypeFilesystemHistory::EmergencyRoObserved`，未执行 fsck/remount/fsync 实验 |
| CARGO_HOME | 项目目录 | `…/cache/cargo-linux-primary-v1`（offline vendor 完整） |

## 2. 工作区清单（两机一致）

`python3 -I tools/workspace-manifest-md5.py`（聚合 MD5 由该脚本现场产出，两机逐字节相同；为避免自引用，本文档不硬编码聚合值）：

- total_paths：617；tracked_modified：17；untracked：600
- Cargo.lock MD5：**`bb48df4897a17ca3d2281e303f6250f0`**（两机相同）
- rsync 同步排除 `target/`、`.git/`；oracle 在 fwq 重新生成后 MD5 不变（字节可复现）。

## 3. 历史 Oracle Corpus MD5（全部保持，未改写）

| 阶段 | corpus | MD5 |
|---|---|---|
| P23 | store-authority-durable-decision | `a83a56ce1fea3cc01d2a9303300e9fd3` |
| P24 | authority-enforcement-transaction | `ca8537c467e28ce6550ca7027cc434b5` |
| P25 | authority-freshness-repair-transaction | `9a3382e86a22ebe200b36a5681909300` |
| P26 | execution-security-closure | `89d8ed868593f34e2b97325c2e9f3113` |
| P27 | trusted-boundary-transaction（新） | `463621cee060ef6703229daacda04cf7` |

## 4. 测试与门禁（两机逐项相同）

| 证据 | 本地 | fwq |
|---|---|---|
| 全工作区测试 | 1765 passed / 0 failed / 0 ignored | 1765 / 0 / 0 |
| `test result` 结果行 | 211 | 211 |
| 二进制清单（去构建哈希） | 186 Running，与 fwq `diff` 为空 | 同 |
| 逐二进制计数（去耗时） | 与 fwq `diff` 为空 | 同 |
| runtime doctest compile_fail | 8/8 | 8/8 |
| fmt `--check` | FMT_OK | FMT_OK |
| clippy `--workspace --all-targets` | 0 warning/error | 0 |
| spec-check 门禁 | 19/19 EXIT=0 | 19/19 EXIT=0 |
| release probe | 48 负例 PASS（错误码白名单内） | 48 负例 PASS |
| release 构建 af-audit-runtime | Finished | Finished |
| gate-19 oracle | 112/112，模型 0 错误 | 112/112，模型 0 错误 |

计数演进：1712（P26 终态）→ 1765（P27，+53：runtime +44 跨 6 个新二进制，af-spec +9）；结果行 204 → 211。

## 5. 新增测试二进制与用例数

| 二进制 | crate | 用例 |
|---|---|---|
| trusted_authority | af-audit-runtime | 11 |
| repair_identity | af-audit-runtime | 9 |
| canonical_precommit | af-audit-runtime | 8 |
| security_fact_separation | af-audit-runtime | 6 |
| durable_prototype_admission | af-audit-runtime | 6 |
| p27_matrix | af-audit-runtime | 4 |
| trusted_boundary_transaction | af-spec | 9 |

## 6. 冻结面与治理（两机相同）

- 22 journal events / 11 commands / 13 opcodes / 5 decisions 不变；ABI 775、14 HashV1 domain 不变；
- Journal/Reducer/P3/Analysis8/portable golden 零修改；P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied = false`；
- 治理：ratified_decisions=0、field_closed=0、machine_registered=0、conformance_frozen=0；release_readiness=`RELEASE_BLOCKED`；
- 无新外部依赖（Cargo.lock 内容 MD5 不变）；无网络/Provider/Signing/fsync/rename 实验；
- 诊断纯新增 TBV-001..028；AEV/FTV/ECV/SAV/MGV/PBV/AHV/AUV/CPC 全部保留不重编号。

## 7. 与 P26 补遗的叙事差异登记

- P26 补遗记录 porcelain 577 行（17 M / 560 ??）；P27 终态 manifest 为 617 路径（17 M / 600 untracked）。git 直接 porcelain 与 manifest 脚本对未跟踪文件的聚合口径不同；以 manifest 脚本现场产出的聚合 MD5 为字节级权威，两机一致。
- P26 报告称 probe 36 负例，其编号在 #30 处有缺口（实际 35 个连续编号 1–29、31–36）。P27 补齐 #30（流私有幂等映射）并新增 #37–#48 共 12 个 P27 负例，最终为 1–48 连续、无重复的 48 个编译负例。

## 8. 仍阻断项（未解除）

ProductionAuthorityRoot、跨进程权威线性化、durable 单用途消费、durable ACK 语义、外部 exactly-once、专用测试分区/管理员批准、正式 wire 类别词汇、生产 Policy Authority Store。RELEASE_BLOCKED 保持。
