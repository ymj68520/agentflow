# P25 事务化 Repair 一致性（INV-P25-02）

> **文档编号**：AF-REPAIR-TRANSACTION-P25@1
> **日期**：2026-11-07
> **机器投影**：`repair-transaction.draft.json`
> **真实测试**：`tests/repair_transaction.rs`（6 测试）
> **纪律**：Proof 消费与 Audit Append 要么一起提交，要么都不可观测。

## 1. P24 顺序缺口（源码审计）

P24 `execute_repair_authorized` 在第 392 行先 `proof_registry.record_use`，
第 452 行才 `stream.append`。append 失败（AUV-002/005 等）会留下
“Proof Consumed = true、Append Committed = false”的可观测状态。

## 2. R-A 单所有者模型

`RepairTransactionCoordinator` 同时持有 `AuditStream` 与
`RepairProofUseRegistry`：

1. `prepare`：stream 身份、head、快照重解析、证据匹配全部检查，**零变更**；
2. `commit`：先查幂等索引，再 clone stream 与 ledger，在候选上登记消费、
   执行 append；
3. 候选任何一步失败直接丢弃，coordinator 正式状态不变；
4. 完全成功后一次性替换，写入 `committed` 事务索引（FTV-009 不可达）。

## 3. 五个事务事实

`CHECKED → CONSUMPTION_RESERVED → APPEND_ATTEMPTED →
APPEND_COMMITTED_IN_MODEL → REPAIR_TERMINAL_CONFIRMED`，机器 token 固定，
Prepare 与 Commit 事实不可互换。

## 4. 幂等与冲突

- 同 transaction id + 同 backfill 材料：返回原记录，`newly_appended=false`；
- 同 id + 不同材料（operation id 或 backfill key）：FTV-013 拒绝；
- 跨 stream：SAV-012 拒绝且零追加；head 变化：FTV-012；
- 撤销/过期权威在 prepare 阶段以 FTV-011/SAV-010 拒绝。

## 5. R-B 独立所有者边界

当 ledger 与 stream 由不同对象独立提交时，不假设原子性：
`repair_partial_commit_markers()` 输出
`REPAIR_PARTIAL_COMMIT_DETECTED` 与 `REPAIR_RECONCILIATION_REQUIRED`，
部分提交窗口显式暴露（FTV-022 守卫），禁止自动第二次 backfill。

## 6. 不变量保持

append-only、不签发 grant、不驱动 reducer、Legal Hold 与 correction
闭包不回归；P24 的扁平 `execute_repair_authorized` 保留供既有调用方使用，
新事务路径是其安全替代。
