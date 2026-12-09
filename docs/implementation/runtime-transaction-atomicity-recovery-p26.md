# P26 事务原子边界与恢复事实（INV-P26-05）

> **文档编号**：AF-TRANSACTION-ATOMICITY-P26@1
> **日期**：2026-11-09
> **机器投影**：`crash-recovery.draft.json`
> **真实测试**：`tests/da_transaction.rs`、`tests/repair_transaction.rs`、`tests/repair_path_closure.rs`
> **纪律**：四事实平面不合并；缺回执不得推断未执行。

## 1. 单一受控提交边界

D-A 后端的 proof 消费、permit 消费、admission 状态、start intent、CAS revision、
fence/generation 与 authority expectation 七类事实在一个 clone-and-swap 候选上提交。
P26 在同一 `&mut self` 序列的状态替换前插入强制 `CommitAuthorityGuard::check`，
守卫失败即丢弃候选，外部观察不到部分消费。模型不声称跨进程线性化，
`PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED` 保持。

## 2. Repair 原子状态集

`execute_borrowed` 的单事务共同处理：repair operation identity、当前权威解析与
撤销状态、proof consumption、stream head/seq、append idempotency、backfill record、
事务修订与 terminal state。prepare 全部前置且零变更，因此
`Repair Proof Consumed ⇔ Matching Repair Commit Fact` 在 R-A 可信完整状态下成立；
R-B 分离所有者不满足该等价，由部分提交标记独立表达。

## 3. 四事实平面（不回归 P22）

Audit Persistence、Admission、Invocation、Outcome 保持独立：

- audit committed ≠ admission committed ≠ action start recorded；
- provider invocation may have occurred 与 outcome observed/UNKNOWN 区分；
- commit ACK 丢失只触发权威状态查询（ECV-014），不推断未提交；
- store/ledger/stream 缺失时，新建空实例不得推断事务未发生（ECV-020）。

## 4. 三类恢复与易失诚实性

Process-local Model Recovery 与 TEST_ONLY Snapshot Recovery 是当前仅有的模型证据；
Production Durable Recovery 需要真实存储、commit ACK 与 fence 合同，P26 不可达。
内存销毁返回 `VOLATILE_STATE_LOST`，恢复证据不足时 ECV-022，UNKNOWN 自动重试 ECV-021，
模型证据冒充 durable 恢复 ECV-023。
