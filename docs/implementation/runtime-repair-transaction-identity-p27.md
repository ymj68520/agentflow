# P27 Repair 事务身份统一（INV-P27-02，RI-01..16）

> INTERNAL DRAFT。源码：`repair_transaction.rs`、`repair_authority.rs`。

## 1. 问题（previous gap）

P26 有两个成功入口：`RepairTransactionCoordinator::commit`（持有私有 `committed` 索引）与扁平 `execute_repair_authorized → execute_borrowed`（接受外部 stream/registry，无事务身份、无索引）。同一 repair 可在两个 API 下产生不同的幂等/冲突/恢复事实；`RepairTransactionIdentity::new` 接受任意字符串且扁平路径不使用它。

## 2. 实现

- **聚合所有者** `RepairTransactionLedger`：单一结构持有 `stream`、`proof_registry`、`committed: BTreeMap<身份, RepairCommittedFact>`、`proof_index: BTreeMap<proof, 身份>`。
- **单一写核心** `ledger.commit(identity, …)`：身份/索引检查与全部 prepare 先于突变；在 ledger 克隆上做 record_use + 受保护追加 + 事实登记，最后**一次** `*self = candidate` 发布（取代 P25/P26 的两个顺序赋值，消除 §7.4 panic 窗口）。
- **统一规则**：
  - 同身份 + 同（operation, backfill, proof）指纹 → 幂等返回，不追加；
  - 同身份 + 不同材料 → TBV-014；
  - 同 proof + 不同身份 → TBV-015；
  - 空身份 → `RepairTransactionIdentity::create` 返回 TBV-013。
- **扁平入口委托**：`execute_repair_authorized(&mut ledger, &identity, …, &source, &handle, …)` 与 coordinator 走同一方法，共享索引与恢复事实；coordinator 退化为 ledger 的薄适配器。
- **密封事实** `RepairCommittedFact` 私有字段，外部无法伪造"已提交 repair"；`proof` 仍由 `issue_proof_resolved`/新增 `issue_repair_proof_trusted` 经解析器签发。

## 3. 证据

`repair_identity.rs` 9 项（空身份、共享索引、冲突、proof 复用、幂等重投递、失败零消费、直接追加拒绝、直接 record_use 不产生事实、未知身份=易失丢失）；D/E 组 oracle 24 case；P27-F13..F18、T08..T12。

## 4. 剩余阻断

R-B 独立所有者仍只能对账不能原子化；durable 幂等索引与 ACK 语义缺失；内存索引销毁后不可重建（诚实返回 VOLATILE_STATE_LOST）。
