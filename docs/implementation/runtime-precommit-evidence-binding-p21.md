# P21 提交前证据绑定（Pre-commit Evidence Binding）

> **文档编号**：AF-PRECOMMIT-P21@1
> **日期**：2026-11-06
> **机器投影**：`precommit-binding.draft.json`
> **真实测试**：`tests/precommit_binding.rs`（9）、oracle B 组（10）
> **纪律**：INV-P21-02——witness 不得为提交后才出现的 action 上下文补造绑定。

## 1. P20 缺口审计（任务 §6.1）

P20 的 action 上下文在 `issue_test_witness` 时才附加：记录先提交、witness 后绑定，
存在“把无关记录关联到另一 action”的结构可能。P21 在提交前引入
`PreCommitActionBinding`，关闭该窗口。

## 2. 绑定材料（13 字段）

action_id、exact intent digest、run_id、execution_epoch、required_scope、
operation_kind、target_resource、authority_object_identity、authority_revision、
policy/grant reference、owner generation、audit append identity，以及固定
schema draft version；safety overlay 无机器来源，经 `unsourced_fields()` 显式 BLOCKED。

## 3. 承诺链（不改 P18 摘要算法）

```text
PreCommitActionBinding
  → commitment()：长度前缀帧哈希（13 帧，无字符串拼接）
  → bound_idempotency_key()：bound:<append>:<commitment16>
  → AuditRecordCore.idempotency_key（P18 record digest 已对该帧取摘要）
  → Audit Record Digest → ModelCommitFact → bound witness → mandatory admission
```

因此既有 record digest 天然承诺完整绑定；P18/P19/P20 历史制品字节零改动，
无第 15 个 digest domain，无新正式编码。

## 4. 提交后重绑定防护（任务 §7.1 全覆盖）

| 反例 | 结果 |
|---|---|
| 记录给 action A、witness 请求 action B | MGV-007（PRE-05） |
| 同 action 不同 intent | MGV-007（PRE-06） |
| 不同 run/epoch | MGV-007（PRE-07） |
| 不同 authority revision | MGV-007（PRE-08） |
| STAGED 冒充 COMMITTED | MGV-008（PRE-09）；无 fact 即无 witness |
| 未绑定记录签发 witness | `issue_bound_test_witness` 先过 `verify_committed_binding`，失败 MGV-007 |
| 相同 digest 的错误 stream/seq | commit fact generation 不匹配，MGV-008 |

`issue_bound_test_witness` 从**实际已提交 record** 重算承诺并与 binding 比对，
调用方后提供的 binding 永远不会被当作提交事实（任务 §7.2）。

## 5. 确定性与版本

`commitment()` 对相同绑定幂等、任一字段变化即变化（PRE-01/02 实测）；
schema version 固定 `agentflow.internal.precommit-action-binding/1-draft`；
未来若 digest 输入变化，必须新版本化候选而非替换历史投影（任务 §6.4）。
