# P23 Durable 事务条件决策

> **文档编号**：AF-DURABLE-DECISION-P23@1
> **日期**：2026-11-07
> **机器投影**：`durable-decision.draft.json`
> **真实测试**：`tests/durable_decision.rs`（9）、oracle F/G/H/I 组
> **纪律**：INV-P23-05——条件选型不是生产持久实现。

## 1. 统一模拟框架

D-A/D-B/D-C 在同一 24 故障点（P22-C01..C24）集合下比较，每 outcome 含
scenario/candidate/fault/committed/unknown/recovery/evidence_level，共 72 个确定性结果，
全部 MODEL_VERIFIED。

## 2. 十四维矩阵要点

- D-A 单权威事务：内部原子面最小，但外部 provider 效果无法纳入原子提交；
  缺 durable ACK 与跨进程 owner identity 合同；
- D-B 分离存储：部分提交是固有非原子窗口（SAV-019），需要显式关联协议、
  双 ACK 语义、stale writer 规则，协调复杂度最高；
- D-C Outbox：intent/dispatch 分离，重投递复用逻辑 action id，但硬依赖
  provider idempotency（缺失即 SAV-020 阻断盲重试），不成为第二份 canonical journal。

## 3. 条件性结论

`CONDITIONALLY_PREFERRED_D_A`：单权威事务边界最清晰，与 P9 fence 模型兼容，
作为下一阶段受限原型候选。前置未决条件（不解决不得进入生产）：
audit 关联、外部 effect UNKNOWN、owner fence、真实持久 ACK、兼容性。
若关键机器合同缺失则本应 `NO_ADMISSIBLE_CANDIDATE`；当前证据支持条件性 D-A 而非批准。

## 4. 禁止输出

无 `DURABLE_BACKEND_APPROVED`、`PRODUCTION_TRANSACTION_RATIFIED`；
`reject_durable_overclaim` 对生产声称返回 SAV-019，对无 idempotency 假设返回 SAV-020。
