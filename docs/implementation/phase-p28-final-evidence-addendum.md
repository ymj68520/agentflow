# P28 最终证据补遗：终态清单独立重算与双机字节对账

> 文档编号：AF-PHASE-P28-FINAL-EVIDENCE-ADDENDUM@1
> 日期：2026-11-09（P29 §1.3 要求产出）
> 纪律：零 commit/push/merge；两机 HEAD 均为 `af141eaa3b3c45cb7aad2b683792efc5c79cc327`；INTERNAL DRAFT / RELEASE_BLOCKED。

## 1. 为什么需要本补遗

P28 摘要报告与 A–T 报告引用了终态聚合 `1b17372a…`，但文档包未附带产生该值的完整逐文件清单。本补遗按 P29 §1.3 独立重算、固化快照、双机比对，并登记文档写入前后的口径变化。

## 2. 聚合算法（唯一权威，不可替换为历史不可重现算法）

工具：`tools/workspace-manifest-md5.py`（P24 起登记，stdlib only、只读、不调用任何突变 git 命令）。

- 输入集合：`git status --porcelain=v1 -uall -z` 的完整路径集（tracked-modified + 未跟踪目录全部展开），排除任意层级的 `target/`；
- 每行：`<md5>  <status>  <path>`，按 path 排序；
- 聚合 MD5 = 完整 manifest 文本（行间 `\n`、末行带尾换行）的 MD5；
- `--manifest` 落盘文件**只含逐文件行**，不含 stdout 的 generator/aggregate 头，因此快照文件自身的 `md5sum` 等于聚合值，这是构造方式决定的恒等关系，不是「文档包含自身哈希」的循环。

## 3. P28 终态独立重算结果（P29 任何代码改动之前）

| 项 | 值 |
|---|---|
| 聚合 MD5（现场重算） | `1b17372ad4d7e79a6fb8a6c94768e0a2` |
| total_paths | 652 |
| tracked_modified | 17 |
| untracked | 635 |
| 逐文件快照 | `docs/implementation/evidence/p28-terminal-baseline-manifest.txt`（652 行） |
| 快照文件 md5sum | `1b17372ad4d7e79a6fb8a6c94768e0a2`（与聚合恒等，见 §2） |
| Cargo.lock 内容 MD5 | `bb48df4897a17ca3d2281e303f6250f0` |

## 4. 双机字节级对账

| 项 | 本地（HP Z1 G9，rustc 1.96.1） | fwq（suma-W40P，rustc 1.91.1） |
|---|---|---|
| HEAD | `af141eaa3b…` | `af141eaa3b…` |
| 聚合 MD5 | `1b17372a…` | `1b17372a…` |
| total_paths / M / ?? | 652 / 17 / 635 | 652 / 17 / 635 |
| 完整 manifest 逐行 `diff` | 与 fwq 副本 **空 diff（652 行逐字节相同）** | 同 |
| fwq 挂载 | — | ext4 rw，487 GiB 可用，inode 空闲；P25 emergency_ro 保留为环境历史 |

fwq 侧命令：`python3 -I tools/workspace-manifest-md5.py --manifest /tmp/fwq-p28-manifest.txt`；快照经 ssh 取回后与本地 `/tmp` 快照 `diff` 为空。

## 5. 文档写入前后的清单变化解释

1. P28 的全部交付物（PAV 模块、commit_binding、矩阵、gate-20、oracle、probe #49–60、drafts、Coverage §32、11 份主题文档与 A–T 报告）在 P28 终态哈希被引用之前已落盘，因此**全部包含在 652 路径快照内**；
2. 本补遗、`p28-terminal-baseline-manifest.txt` 快照、P29 入口清单及后续 P29 代码/文档是 P29 新增路径，会产生**新的聚合值**；它们属于 P29 状态，绝不回填进 P28 快照，快照文件写入后不再重新生成；
3. 因此本文档可以安全引用 `1b17372a…`：被引用的快照已独立冻结，不随本文档的写入而变化，不存在自引用循环；
4. 快照只覆盖 porcelain 工作树路径，`.git/` 与 `target/` 不在口径内；两机对同口径输入得到同值，证明内容层面字节一致，与构建主机无关。

## 6. P28 终态功能证据（P29 §1.2 现场复核）

| 证据 | 本地结果 |
|---|---|
| 全工作区测试 | 1799 passed / 0 failed / 0 ignored；216 个 `test result` 行、216 个 `running` 行 |
| spec-check 门禁 | 20/20 EXIT=0（含 gate-20 protected-append-binding-closure，oracle 120/120） |
| 历史 corpus MD5 | P23 `a83a56ce…`、P24 `ca8537c4…`、P25 `9a3382e8…`、P26 `89d8ed86…`、P27 `463621ce…`、P28 `60c84654…` 全部不变 |
| release probe | verify.sh PASS，1–60 连续编译负例，错误均在白名单（无环境性 E0432） |
| fmt | `--check` FMT_OK |
| clippy | `--workspace --all-targets --all-features -D warnings` exit 0 |
| 治理四计数 | ratified=0 / field_closed=0 / machine_registered=0 / conformance_frozen=0；RELEASE_BLOCKED |

## 7. 仍阻断项（P28 移交 P29，未解除）

生产权威根、跨进程权威线性化、durable 单用途消费、生产 commit ACK、外部 exactly-once、加密锚点、专用测试分区/管理员批准、fwq emergency_ro 环境历史、正式 wire 类别词汇。P29 仅在内存模型内强化消费语义与权限域，不解除上述任何阻断。
