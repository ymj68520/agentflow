# AF-PHASE-P25-FINAL-EVIDENCE-RECONCILIATION@1

> **文档编号**：AF-PHASE-P25-FINAL-EVIDENCE-RECONCILIATION@1
> **日期**：2026-11-09
> **触发**：P26 规范 §1.3 要求对账 P25 三个聚合摘要、P24 510→511 变化与历史异常
> **方法**：仅使用 `tools/workspace-manifest-md5.py` 可复现口径；不修改任何历史数据
> **纪律**：无法独立复现的历史数据标记 `HISTORICAL_EVIDENCE_UNVERIFIABLE`

## 1. P25 三个聚合摘要的时点、算法与文件集合

| 摘要 | 生成时点 | total / M / ?? | 算法口径 | 文件集合 |
|---|---|---|---|---|
| `5f328ca5dd3c050585acf3c2d2bb38e9` | P25 报告创建前首次采集 | 547 / 17 / 530 | manifest 脚本（NUL 分隔 porcelain + 每文件 md5 再聚合） | 含 P24 全部交付，不含 P25 报告 |
| `0b3fa370abd1147673c6d9693c8fc856` | P25 附录 U.1–U.3 写入后 | 547 / 17 / 530 | 同上 | 路径集合不变，报告内容变化 |
| `d67fd19c98d4adb4ffc09943ca2e29b1` | P25 附录 U.4 写入后（最终态） | 547 / 17 / 530 | 同上 | 路径集合不变，报告再次内容变化 |

可复现事实：P26 启动时本地与 fwq（故障恢复并 rsync 补齐后）重算均为
`d67fd19c…`，路径计数 547/17/530。三个历史值的路径数相同，差异只来自
同一份阶段报告文件的两次追加，符合“路径集合不变、内容摘要变化”的预期。

## 2. fwq emergency_ro 造成的两机分歧

P25 复核期间 fwq 根盘进入 ext4 `emergency_ro`，最终报告无法写回 fwq 原盘，
导致：

- fwq 原盘工作区停留在 `5f328ca5…`（报告写入前）；
- 本地推进到 `0b3fa370…`、`d67fd19c…`；
- P25 的 1685/200 测试证据在 `/dev/shm` 临时副本取得，标记为
  `TMPFS_VALIDATION_ONLY`。

P26 启动前 fwq 根盘恢复可写（`mount` 显示 `rw,relatime`，无 emergency_ro），
经 rsync `--checksum` 补齐后两机清单聚合一致（`d67fd19c…`）。P26 的双机
验收因此在恢复后的正常磁盘上进行，不再是 tmpfs 限定证据。

## 3. P24 510→511 清单变化的原始证据

P24 报告正文 Q 节首次采集为 510/17/493，A–T 报告文件创建后为 511/17/494。
新增路径经时序核对确认为：

```text
docs/implementation/phase-spec-p24-authority-enforcement-transaction-report.md
```

该文件属于 untracked（??），故仅 untracked 计数 +1，tracked_modified 恒为 17。
P26 复核确认该文件当前仍在工作区，结论可由 `git status --porcelain` 与
manifest 清单独立复现。

## 4. 历史异常：不同文件数被记录为相同聚合 MD5

`phase-p24-final-evidence-addendum.md` 第 13–14 行把 510 与 511 两个**不同
路径数**的清单记录为相同聚合值 `9859134987009d96fa653fbe4baf7fb5`，其解释
（报告文件在 510 采集时不存在）在逻辑上不能使两个不同行数的清单产生相同
MD5。

处置结论：

- 该记录的**等价性无法用当前工作区独立复现**（当时的 510 行清单未持久化），
  标记为 `HISTORICAL_EVIDENCE_UNVERIFIABLE`；
- 不修改 P24 补遗原文（历史数据保持），仅在本文件纠正解释；
- 后续阶段（P25、P26）一律以 manifest 脚本的实时重算值为准，不再引用该
  等价性主张；
- P24 的可独立复现终态是含报告的 511 路径清单，其后续聚合在 P24 附录 U
  追加后变为 `68dbb45a…`，该终态已被 P25 基线（547 路径）继承。

## 5. P18–P25 Oracle 与投影的字节保持

P26 启动时复核：

- P23 corpus `a83a56ce1fea3cc01d2a9303300e9fd3`；
- P24 corpus `ca8537c467e28ce6550ca7027cc434b5`；
- P25 corpus `9a3382e86a22ebe200b36a5681909300`；

三者均可由对应 `tools/*-oracle.py` 以 `python3 -I` 重新生成且摘要不变。
P26 不重写这些历史语料；任何历史证据的不可验证项只在新增文档中标记，
不回改原始文件。
