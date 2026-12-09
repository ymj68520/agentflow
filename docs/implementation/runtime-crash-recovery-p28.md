# P28 崩溃/恢复事实（PAV-025，规范 §7.2）

> INTERNAL DRAFT。源码：`repair_transaction.rs`、`transaction.rs`、`fact_separation.rs`。

## 1. 恢复纪律（不允许从单一事实推导后续事实）

- ACK 丢失只能查询对应权威状态，幂等索引返回同一事实（PC-10/PAV-025），不重新执行；
- 缺权威恢复证据时保持 UNKNOWN / RECONCILIATION_REQUIRED / VOLATILE_STATE_LOST，绝不自动转 NOT_APPLIED（TBV-025/026 保留）；
- repair ledger 一次聚合 swap 消除 P25/P26 的两个顺序赋值窗口，正常返回路径无中间可观察状态；
- R-B 部分提交继续以 `REPAIR_PARTIAL_COMMIT_DETECTED`/`RECONCILIATION_REQUIRED` 标记；D-C outbox 无 provider 合同则 redelivery 被 AEV-023 拒绝，不成为第二本 journal。

## 2. 易失诚实性

未知 repair 事务身份 → `VOLATILE_STATE_LOST`；proof 索引/committed 索引销毁后不可重建，模型不声称 durable 恢复。P28 的 permit 绑定同样是内存态，进程重启后须经权威路径重新签发。

## 3. 证据

H 组 oracle 12 case；`repair_identity`、`da_transaction`、`closure_recovery`、`crash_recovery` 回归全绿；P28-T14 残余风险明确。
