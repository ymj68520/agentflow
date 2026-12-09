# P25 D-A 事务提交门加固（spec §8）

> **文档编号**：AF-DA-HARDENING-P25@1
> **日期**：2026-11-07
> **机器投影**：`commit-preconditions.draft.json`
> **真实测试**：`tests/da_transaction.rs`、`tests/authority_freshness.rs`
> **纪律**：复用 P24 后端与八态，不新增第二套事务体系，不提升成熟度。

## 1. 状态表达

P24 的八个 `TransactionState` 全部保留；P25 通过附加事实（authority
revision、fence、CAS expectation）表达新条件，而非重复枚举。
`AdmissionTransactionRequest` 新增可选 `freshness:
Option<&CommitAuthorityExpectation>`：缺省时只适用 P24 入口检查，提供时
在 clone-and-swap 之前强制提交点重验。

## 2. 提交前置链

```text
Begin → Prepare with Expected Revisions → Resolve Current Authority
→ Owner/Fence 检查 → CAS 版本检查 → Proof/Witness 检查
→ CommitAuthorityGuard::check（提交点）→ Atomic Model Commit
```

守卫失败映射为 `UntrustedTransactionState`，detail 携带精确 FTV 码，
committed_count 不增长。

## 3. 并发规则（确定性）

- 两个 writer 持有相同 expected CAS：单胜者，败者 FTV-007；
- 持有不同权威修订：提交点 FTV-001；
- 一方 owner takeover：旧 fence 提交 FTV-003；
- 相同 transaction id 重投递：action/intent 全一致才幂等，否则 FTV-006。

## 4. 原子状态集扩展

P24 六类事实之外，提交现在同时与 `CommitAuthorityExpectation` 绑定的
authority revision 一致。失败语义不变：不消耗 permit/proof、不推进
admission、不增加 start intent、不清除 UNKNOWN、不触碰 journal。

## 5. 成熟度边界

`DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED` 保留；P25 只增加内部证据，
允许声明 `DA_TRANSACTION_COMMIT_PRECONDITIONS_VERIFIED`。任何真实 durable
atomicity 仍由 FTV-020 与 `RELEASE_BLOCKED` 阻断。
