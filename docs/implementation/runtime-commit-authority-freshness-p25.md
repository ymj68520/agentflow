# P25 提交时权威新鲜性（INV-P25-01）

> **文档编号**：AF-COMMIT-FRESHNESS-P25@1
> **日期**：2026-11-07
> **机器投影**：`authority-freshness.draft.json`
> **真实测试**：`tests/authority_freshness.rs`（10 测试）、第 17 门禁 A 组
> **纪律**：Prepare 证据不能授权后续 Commit；提交必须与当前权威状态逐项一致。

## 1. P24 TOCTOU 窗口（源码审计）

P24 的 `InMemoryTransactionBackend::run` 只在入口调用一次
`registry.verify_admission`，随后约 150 行才进入 clone-and-swap 提交；
`MandatoryActionGate::admit` 与后端 `run` 也是两次独立调用。权威状态在两次
调用之间可以变化，而提交仍使用旧证明。P25 把“当前权威读取”移到提交点。

## 2. 密封期望与三事实

- `CommitAuthorityExpectation::for_context` 在 Prepare 时从**当前** registry
  绑定 12 个字段：实例身份、权威修订号、store generation、ledger owner、
  run/epoch、fence、action、intent、proof/policy 引用、期望 CAS 修订。
- `CommitFreshnessStage` 明确区分 `PREPARE_AUTHORITY_VERIFIED`、
  `COMMIT_AUTHORITY_VERIFIED`、`COMMIT_STATE_COMMITTED_IN_MODEL`，
  Prepare proof 不能冒充 Commit proof。
- registry 新增单调 `authority_revision`，register 与 token 签发均递增；
  token/context/current_owner 全部记录该修订号。

## 3. 提交点守卫（CommitAuthorityGuard::check）

在单一受控提交之前按序比较：current owner 存在性（FTV-008）、generation
（FTV-002）、ledger owner（FTV-004）、store view 一致性、fence（FTV-003）、
CAS（FTV-007）、权威修订号（FTV-001）。任一不匹配失败关闭，无消费状态变更。
检查同时读取 registry `current_owner` 与 store 所有权视图，不依赖连续两次
`verify()` 的跨对象线性化假设。

## 4. AF-01..AF-12 覆盖

| AF | 变化 | 诊断 |
|---|---|---|
| 01 修订号增加 / 02 generation / 03 takeover / 04 ledger owner | FTV-001/002/003/004 |
| 05 grant 撤销 / 06 policy 收窄 / 10 证据撤销 | FTV-005 |
| 07 intent 变化 / 12 同 id 冲突材料 | FTV-006 |
| 08 binding 变化 | FTV-018；09 CAS 推进 FTV-007；11 token 取代 FTV-008 |

失败路径断言 `committed_transaction_count` 与 start 计数不增长。

## 5. 重投递冲突

相同 transaction id 现在比较 action id 与 intent digest；一致走幂等返回，
不一致直接 `TransactionCasConflict`（AF-12/FTV-006），不再仅因 id 相同就成功。
