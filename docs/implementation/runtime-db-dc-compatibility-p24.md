# P24 D-B / D-C 兼容性回归（spec §14）

> **文档编号**：AF-DB-DC-COMPAT-P24@1
> **日期**：2026-11-07
> **机器投影**：`db-dc-compatibility.draft.json`
> **真实测试**：`tests/db_dc_compatibility.rs`（7 测试）、
> `tests/da_transaction.rs::db_partial_commit_and_dc_outbox_keep_their_boundaries`
> **纪律**：D-A 的进程内 CAS 不是跨 store 原子性；outbox 不是第二本 journal。

## 1. D-B 分离 store 的部分提交

P22 `simulate_db(P22Fault::C23/C11)` 继续暴露 `non_atomic_window`：
audit 已提交而 action store 失败时，输出
`PARTIAL_COMMIT_DETECTED` 与 `RECONCILIATION_REQUIRED` 两个标记
（`db_partial_commit_markers()`）。把部分提交报成原子事务由 AEV-022 拒绝；
同一故障类在 D-A 下不产生跨 store 窗口，差异可观测、可断言。

## 2. D-C Action Intent Outbox

`ActionIntentOutboxCandidate` 是内部执行意图候选：

- `enqueue` 以逻辑 action id 为键，重投不新增条目（单逻辑 action）；
- `redeliver(action_id, provider_idempotency_contract_present)`：
  无合同直接 AEV-023；有合同返回原 intent digest；
- 不创建 grant、不写 canonical journal、不改变 journal 事件计数（22 不变）。

`simulate_dc` 保持：即使 outbox 自身原子提交，外部效果窗口在缺
idempotency 合同时仍然打开（C21），C24 的幂等重投复用逻辑 action id。

## 3. 与 P23 决策的关系

`conditional_decision()` 仍为 `ConditionallyPreferredDA`；P24 的内存原型为
该结论补充了执行证据（故障表 24 项、原子状态集、ACK 恢复路径），但没有
把候选提升为生产批准：SAV-019/SAV-020 与 AEV-022/AEV-023/AEV-024 共同
守住过度主张。

## 4. 回归断言

- `simulate_da` 对全部 P22Fault 恒无 `non_atomic_window`；
- D-B 单侧未知必须 reconciliation；
- outbox 长度在重投后保持 1；
- P22/P23 历史模拟函数与语料计数不变。
