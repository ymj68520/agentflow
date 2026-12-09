# P23 Store 生命周期与恢复语义

> **文档编号**：AF-STORE-LIFECYCLE-P23@1
> **日期**：2026-11-07
> **机器投影**：`store-lifecycle.draft.json`
> **真实测试**：`tests/store_authority_provenance.rs`、oracle A/B 组
> **纪律**：新 store 不自动继承旧 permit 消费资格。

## 1. 生命周期八态

`StoreLifecycleState`：Created / AuthorityBound / Active / HandoffPrepared /
OwnerChanged / Recovering / Recovered / Retired。同一 logical identity 的不同实例
不能自行宣称共同所有权；handoff 必须经 registry 显式 generation 推进。

## 2. 状态规则

- 新 generation 使旧 permit 失效（SAV-004），old owner 不得提交新 transition；
- Store 重建不继承消费权限，空 ledger 不得推断 permit 未消费；
- ledger 丢失导致阻断或 reconciliation（SAV-006），UNKNOWN 不推导 NOT_APPLIED；
- 恢复证据分四级，本轮最高仅测试快照，不宣称跨进程恢复完成。

## 3. 恢复证据边界

| 级别 | 含义 |
|---|---|
| MODEL_STATE_PRESENT | 模型状态存在，lineage 未验证 |
| MODEL_LINEAGE_VERIFIED | generation 链在模型内可追溯 |
| TRUSTED_RECOVERY_SNAPSHOT_AVAILABLE | 测试可信快照可用 |
| DURABLE_RECOVERY_STATE_VERIFIED_BLOCKED | 跨进程 durable 恢复，阻断 |
