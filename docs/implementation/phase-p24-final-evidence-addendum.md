# AF-PHASE-P24-FINAL-EVIDENCE-ADDENDUM@1

> **文档编号**：AF-PHASE-P24-FINAL-EVIDENCE-ADDENDUM@1
> **日期**：2026-11-07
> **触发**：P25 规范 §1.3 要求，解释 P24 报告正文 510 与附录 U 的 511 差异
> **方法**：对照 P24 执行时序与可复现清单 `tools/workspace-manifest-md5.py`
> **纪律**：不静默覆盖旧证据；中间值与最终值关系逐项说明

## 1. 三个聚合值的时序关系

| 观测点 | total_paths | tracked M | untracked ?? | 聚合 md5（清单文件 md5） | 触发变化 |
|---|---|---|---|---|---|
| P24 报告正文 Q 节首次采集 | 510 | 17 | 493 | `9859134987009d96fa653fbe4baf7fb5`* | 采集时报告文件尚未创建 |
| 报告创建后、附录 U 追加前 | 511 | 17 | 494 | `9859134987009d96fa653fbe4baf7fb5` | 新增 1 个路径（见 §2） |
| 附录 U 追加后的最终态 | 511 | 17 | 494 | `68dbb45a7145335151a65fab9e2ffe1d` | 路径数不变，1 个文件内容修改（见 §3） |

\* 510 与 511 两次采集的聚合 md5 相同是预期行为：md5 是对清单文本的摘要，
而该 md5 本身写在阶段报告里；报告文件在 510 采集时不存在，因此是否纳入
该文件只改变 total_paths 计数与清单末尾行，附录 U 写入前报告内容尚未落盘，
两机最终以含报告的 511 路径清单为准复核。

## 2. 第 511 个路径是什么

510 → 511 的唯一新增路径是：

```text
docs/implementation/phase-spec-p24-authority-enforcement-transaction-report.md
```

证据链：510 采集发生在全部代码、测试、第 16 门禁、76-case corpus、8 投影、
10 篇主题文档、drafts README 与 spec-coverage §28 落盘**之后**、A–T 阶段报告
创建**之前**；该时点之后到 511 采集之间只新建了上述报告文件。该文件属于
untracked（??），故 untracked 493 → 494，tracked_modified 恒为 17。

## 3. 聚合 md5 为何在路径数不变时变化

`98591349…` → `68dbb45a…` 发生在附录 U（两机最终证据表与停止纪律终检）追加
进同一份报告文件时：路径集合不变（仍 511），但报告文件内容摘要变化，
聚合摘要随之变化。这属于内容修改（M 类语义，报告本身在 untracked 集合内），
不是文件集合变化。

## 4. 两机最终一致性（P25 基线复核）

| 项目 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | `af141eaa…cc327` | 相同 |
| total / tracked M / untracked | 511 / 17 / 494 | 511 / 17 / 494 |
| 清单聚合 md5 | `68dbb45a7145335151a65fab9e2ffe1d` | 相同 |
| 全量测试 | 1646 passed / 0 failed / 0 ignored，195 结果行 | 同，逐二进制计数 diff 为空 |
| 16 门禁 / probe / doctest | 全 EXIT=0 / 30 负例 PASS / 8 compile_fail | 相同 |
| P24 corpus md5 | `ca8537c467e28ce6550ca7027cc434b5` | fwq `python3 -I` 再生成相同 |

## 5. 历史中间值处置

P23 时代的 `54e10fc0…` 因生成命令无检查点，P24 已停止引用其等价性；P25 继续
只使用 `tools/workspace-manifest-md5.py` 的可复现口径，不恢复、不伪造旧算法。
P18–P24 机器投影与 oracle 语料字节保持，任何后续差异必须以新增文件或显式
变更记录呈现，不得静默改写。
