# P22 Durable 事务候选模拟

> **文档编号**：AF-DURABLE-SIMULATION-P22@1
> **日期**：2026-11-06
> **机器投影**：`durable-candidates.draft.json`
> **真实测试**：`tests/closure_recovery.rs::durable_*`、oracle G 组（10）
> **纪律**：INV-P22-05——确定性 CAS/内存事务不能替代生产 durable storage。

## 1. 三方案确定性模拟器

| 方案 | transaction_owner | 模拟结论 | evidence_level |
|---|---|---|---|
| D-A 单一权威事务 | 单内存事务 | 故障前无部分提交、CAS 单胜、重投递幂等（D_A_MODEL_VERIFIED） | MODEL_VERIFIED |
| D-B 分离存储+恢复 | 双独立内存对象 | 主动注入部分提交，**非原子窗口真实暴露**（D_B_NON_ATOMIC_WINDOWS_IDENTIFIED） | MODEL_VERIFIED |
| D-C Outbox 候选 | outbox + dispatcher | 重投递复用逻辑 action id；无 provider 幂等合同则 UNKNOWN 阻断（D_C_OUTBOX_MODEL_VERIFIED） | MODEL_VERIFIED |

`run_simulation_matrix()` 产出 24 故障 × 3 方案 = 72 个确定性 outcome，
全部 evidence_level=MODEL_VERIFIED。

## 2. 11 属性对比框架

transaction_owner / atomic_state_set / commit_boundary / fence_requirement /
crash_window / recovery_source / idempotency_requirement / external_unknown_behavior /
compatibility_cost / missing_machine_contract / evidence_level，逐方案记录于投影。

## 3. 阻断与禁止输出

- 无 `PRODUCTION_DURABLE_TRANSACTION_VERIFIED`、`EXTERNAL_EXACTLY_ONCE_VERIFIED` 输出；
- D-B 原子性夸大 → CPC-019；test commit 冒充生产 → CPC-020；
- `ActionIntentOutboxCandidate` 明确不是第二份 Canonical Journal，22 Journal Event 不变；
- Provider Idempotency Contract 缺失时 D-C 拒绝盲重试。

## 4. 下一阶段输入

D-A/D-B/D-C 选型需真实持久化原子性、fence store 与 provider 幂等合同；
当前仅给出“最少未决安全假设”的比较材料，不批准任何方案为生产实现。
