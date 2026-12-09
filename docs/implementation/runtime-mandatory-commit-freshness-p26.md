# P26 强制提交新鲜性（INV-P26-01）

> **文档编号**：AF-MANDATORY-FRESHNESS-P26@1
> **日期**：2026-11-09
> **机器投影**：`mandatory-commit-freshness.draft.json`
> **真实测试**：`tests/authority_freshness.rs`（16）、`tests/da_transaction.rs`、`tests/execution_closure.rs`
> **纪律**：不存在可省略新鲜性验证而成功提交受保护事务的 release 可达路径。

## 1. P25 旁路（源码事实）

P25 `AdmissionTransactionRequest.freshness: Option<&CommitAuthorityExpectation>`，
`InMemoryTransactionBackend::run` 中 `if let Some(expectation)` 守卫意味着传
`None` 即完全跳过 `CommitAuthorityGuard::check`，仍可成功提交。

## 2. 类型级闭包

P26 将字段改为必填引用 `freshness: &CommitAuthorityExpectation`，并新增必填
`authority_snapshot: &AuthoritySnapshot`。`Option` 变体从类型中移除，调用方
在编译期就无法构造“无新鲜性”的受保护事务请求；`da_transaction.rs` 是唯一
请求字面量构造点，已迁移为构造真实 expectation + 活跃 grant 快照。

## 3. 提交点强制比较

`CommitAuthorityGuard::check` 在 clone-and-swap 之前对**当前** registry、
store、snapshot 求值，比较：current owner 存在性、store generation、ledger
owner、store view 一致性、run-owner fence、CAS revision、registry authority
revision，以及实时 grant 对象。守卫与最终状态替换在同一 `&mut self` 受控序列
内，模型单所有者下不存在第二个写者插入窗口；跨进程线性化仍保持
`PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED`。

## 4. 反例与零增长保证

缺失新鲜性（类型阻止）、旧 revision（ECV-002）、takeover（ECV-003）、stale
fence（ECV-003）、stale CAS（ECV-004）、ledger owner 变化（ECV-005）、token
替换（ECV-005）、同 id 冲突 intent（ECV-006）、UNKNOWN 重新准入、gate 后
commit 前撤销（ECV-008）、双 writer 单胜者（ECV-004）均由确定性测试覆盖；
失败路径断言 committed_count、start 计数与 consumption 不增长。

## 5. 词汇兼容

AF 故障枚举保留 P25 的 `expected_diagnostic()`（FTV 码）以维持第 17 门禁与
历史 corpus 字节稳定；P26 新增 `expected_ecv_diagnostic()` 表达闭包语义，
guard 运行时返回 `ExecutionClosureError`（ECV 码），两套词汇各司其职。
