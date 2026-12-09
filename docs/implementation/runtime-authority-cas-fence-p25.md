# P25 权威 CAS / Fence 不变量（spec §3.3/§4/§8）

> **文档编号**：AF-AUTHORITY-CAS-FENCE-P25@1
> **日期**：2026-11-07
> **机器投影**：`commit-preconditions.draft.json`
> **真实测试**：`tests/authority_freshness.rs`、`tests/da_transaction.rs`、
> `tests/admission_atomicity.rs`
> **纪律**：单进程模型内不允许第二个受控写者插入未检查更新。

## 1. 四个提交等式

```text
Prepared Authority Revision == Current Authoritative Revision
Prepared Store Generation    == Current Store Generation
Prepared Fence               == Current Valid Fence
Expected Transaction Rev     == Current State Revision
```

由 `CommitAuthorityGuard::check` 在提交点用当前 registry 与 store 状态求值，
而不是比较 Prepare 阶段的两份旧 snapshot。

## 2. 单一受控提交边界

`InMemoryTransactionBackend` 的提交仍在 clone-and-swap 候选工作集上完成：
proof 消费、permit 消费、admission 状态、start intent、CAS revision、
fence/generation 与权威期望七类事实一次替换。任何守卫失败都在替换前返回，
候选工作集被丢弃，外部观察不到部分消费。

## 3. 确定性并发（无 sleep）

- 两个观察到同一 CAS revision 的写者只有一个胜出，败者 FTV-007；
- 持有不同权威修订号时，守卫先于 CAS 捕获 FTV-001；
- 一方触发 owner takeover，旧 fence 在提交点被 FTV-003 拒绝；
- 同 transaction id 携带不同 context 被识别为冲突（FTV-006）。

## 4. 失败语义

Commit 失败时：不消耗 permit、不消耗 proof、不推进 admission、不增加
start intent、不清除 UNKNOWN、不修改 journal。测试
`failed_commit_leaves_no_partial_state` 与权威新鲜性套件共同固定该行为。

## 5. 与 P24 的关系

P24 的 `verify_admission`（入口检查）保留；P25 新增的是提交点重验。两者
形成“入口准入 + 提交新鲜性”双检查，不创建第二套 store authority，也不声称
跨对象提交线性化——跨进程场景仍需显式 Revision/CAS 合同（当前阻断）。
