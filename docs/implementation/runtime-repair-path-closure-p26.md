# P26 Repair 执行路径统一闭包（INV-P26-02）

> **文档编号**：AF-REPAIR-PATH-CLOSURE-P26@1
> **日期**：2026-11-09
> **机器投影**：`repair-path-closure.draft.json`
> **真实测试**：`tests/repair_path_closure.rs`、`tests/repair_transaction.rs`、`tests/repair_retention.rs`、`tests/repair_issuer_provenance.rs`
> **纪律**：不存在可独立绕过事务协调器、成功追加 Repair Record 的 release 可达路径。

## 1. P25 缺口（源码事实）

P25 `execute_repair_authorized` 是 pub 成功入口，内部顺序执行
`proof_registry.record_use`（392 行）→ `stream.append`（452 行）。append 失败时
proof 已消费，留下可观察的“Consumed=true、Committed=false”半事务；
`RepairTransactionCoordinator` 虽提供 clone-and-swap 安全路径，但不是唯一成功入口。

## 2. 单一事务写核心

P26 在 coordinator 上新增 `pub(crate) execute_borrowed`，封装：

1. `prepare_borrowed`：stream 身份、head、snapshot 重解析、revision、证据匹配，
   全部在任何变更之前；
2. clone stream 与 proof ledger；
3. 在候选上 `record_use` → `plan_repair` → `append`；
4. 完全成功后整体写回借用目标，失败候选丢弃。

`execute_repair_authorized` 改为薄包装，直接委托 `execute_borrowed`，独立的
record_use→append 代码被删除（ECV-011 标记该旧模式）。release 依赖方无法调用
`pub(crate)` 核心（probe E0624 验证），只能通过受控入口进入同一事务边界。

## 3. 等价关系与 R-B 边界

R-A 单所有者模型下满足：

```text
Repair Proof Consumed ⇔ Matching Repair Commit Fact
```

失败路径（head 变化、撤销、证据不匹配）在 prepare 阶段返回，proof 与 stream 均
不变（测试断言 `stream.len()` 与 consumption 不增长）。R-B 独立所有者场景不假设
原子性，由 `REPAIR_PARTIAL_COMMIT_DETECTED` /
`REPAIR_RECONCILIATION_REQUIRED` 显式标记（ECV-022），禁止自动第二次 append。

## 4. 重投递与冲突

同 transaction id + 同材料：返回原结果、`newly_appended=false`；同 id 不同材料：
ECV-006/FTV-013 冲突拒绝；同 proof 跨操作：单次使用登记拒绝（ECV-013/SAV-011）；
ACK 丢失只按 transaction id 查询（ECV-014），不重放 append。
