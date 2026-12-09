# P21 跨进程 Durable Contract 前置分析

> **文档编号**：AF-DURABLE-PREFLIGHT-P21@1
> **日期**：2026-11-06
> **机器投影**：`durable-contract.draft.json`
> **真实测试**：`tests/admission_atomicity.rs::durable_preflight_*`、oracle H 组
> **纪律**：只做设计前置与内部验证，不实现生产持久化；候选不得写成已完成实现。

## 1. 最小持久状态字段（任务 §11.1，15 项）

三类证据状态（投影逐字段标注）：

- `MODEL_VERIFIED`：run_id、execution_epoch、protected_action_id、exact_intent_digest、
  authority_proof_reference、authority_revision（模型内全链路已绑定）；
- `DURABLE_CONTRACT_CANDIDATE`：owner_generation_fence、audit_binding_reference、
  stream_seq_record_digest、commit_generation、admission_state、action_start_state、
  state_revision_cas_version（模型存在，跨进程持久化未建）；
- `BLOCKED_MISSING_MACHINE_CONTRACT`：outcome_or_unknown、reconciliation_reference
  （依赖 provider 幂等合同，尚不存在）。

## 2. 原子性方案比较（任务 §11.2）

| 方案 | 描述 | 状态 |
|---|---|---|
| D-A 单一 Durable Transaction | admission 与 action state 在同一权威事务提交 | DURABLE_CONTRACT_CANDIDATE |
| D-B 分离存储+显式恢复 | audit/action 分库，不可变关联+幂等+fail-closed | DURABLE_CONTRACT_CANDIDATE |
| D-C Journal/Action Outbox | 显式执行意图、转移与对账；非第二份 canonical journal | DURABLE_CONTRACT_CANDIDATE |

三方案均无实现；22 个 Journal Event 词汇零修改，Outbox 候选不成为新 Canonical Journal。

## 3. 十问结论（任务 §11.3，状态分级）

1. 动作状态权威：当前为进程内 `ActionTransitionStore`（MODEL_VERIFIED）；
2. proof 消费与 admission 是否必须同事务：模型内是（单 &mut 边界），跨进程待 D-A/D-B 裁定；
3. commit witness 的持久确认：需要真实存储 ACK（BLOCKED）；
4. stale owner 拒绝：fence 模型已验证，持久 fence store 待建；
5. commit ACK 丢失恢复：C04 模型规则已验证，持久语义待 D-B；
6. 外部效果 UNKNOWN：需要 provider 幂等合同（BLOCKED）；
7. 可安全重试状态：仅 KNOWN_NOT_STARTED；
8. 必须对账状态：OUTCOME_UNKNOWN / RECONCILIATION_REQUIRED；
9. Provider Idempotency Contract：不存在，列入下一阶段输入；
10. 缺失正式 Schema：Run Admission、Action State 持久合同、Reconciliation Reference。

## 4. 阻断声称

`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED` 无构造路径；MGV-018/MGV-019 守卫任何超纲声称；
production status 固定 `BLOCKED_MISSING_MACHINE_CONTRACT`。
