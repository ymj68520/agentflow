# P20 审计提交证明（Audit Commit Witness）

> **文档编号**：AF-COMMIT-WITNESS-P20@1
> **日期**：2026-11-06
> **机器投影**：`commit-witness.draft.json`
> **真实测试**：`tests/commit_witness.rs`（14）、release probe（E0616/E0603/E0596/E0308）
> **纪律**：INV-P20-02——recorder 可用不是提交，模型内提交不是生产持久化；
> INV-P20-03——一个 witness 不能授权第二个动作。

## 1. 五级提交状态（任务 §5.1，严格序）

```text
RECORDER_AVAILABLE → AUDIT_APPEND_ACCEPTED → AUDIT_COMMITTED_IN_MODEL
                  → TEST_COMMIT_WITNESSED → PRODUCTION_DURABLE_COMMIT_VERIFIED
```

- 前两级 `is_committed() == false`，冒充提交即 PBV-011；
- 最高级无任何构造路径，`TestCommitAuthority::production_durable_witness` 恒返回 PBV-013；
- 模型提交被报为生产 durable 即 PBV-012；test witness 进入 production 门禁即 PBV-013。

## 2. 三类证据来源（任务 §5.3）

1. **Caller-provided claim**——调用方自报 `committed=true`：无 API 接受，密封结构私有字段；
2. **Recorder model state**——`TestCommitAuthority` 维护可查询的 `ModelCommitFact` 日志与单调
   `commit_generation`；
3. **Independent test observation**——`issue_test_witness` 在事实核对后产出
   `TEST_COMMIT_WITNESSED` 级 `AuditCommitWitness`（provenance 固定
   `TEST_ONLY_AUDIT_COMMIT_WITNESS`）。

## 3. 提交流程

```text
accept_append（STAGED） → commit_in_model（读取真实 AuditStream 记录，非调用方输入）
                       → ModelCommitReceipt → issue_test_witness（绑定 action/intent/run）
                       → verify_witness（动作前 13 项核对）
```

`commit_in_model` 从真实 stream 读取 seq/digest/idempotency；调用方只给身份与 seq，
无法自造提交事实。STAGED 但无 fact 的身份在 verify 时返回 PBV-011。

## 4. 验证规则（任务 §5.4，13 项）

| 核对 | 失败诊断 |
|---|---|
| production 环境 / 生产级声称 | PBV-013 |
| 状态低于 committed、仅 STAGED | PBV-011 |
| commit generation 无事实/冲突 | PBV-009 |
| fact 与 witness 任一字段不符 | PBV-009 |
| stream 不匹配、seq 无记录、digest 不符、旧 head 被替换 | PBV-009 |
| append identity 与记录 idempotency key 不符 | PBV-009 |
| action_id 不匹配 | PBV-010 |
| intent digest 不匹配 | PBV-010 |
| run/epoch 不匹配 | PBV-010 |
| authority revision 不匹配 | PBV-006 |

## 5. 不可复用（INV-P20-03，C13）

witness 绑定单个 action_id 与单条提交记录；同一 witness 出示给第二个动作在
`verify_witness` 返回 PBV-010，在恢复模型中对应 `P20-F06`/C13 行。

## 6. 编译期隔离

- `AuditCommitWitness` 私有字段：外部字面量构造 E0616，字段写入 E0616；
- 私有模块 `witness_private_support` 外部命名 E0603；
- 经 `records()` 不可变切片变异历史 E0596；
- 不存在 `claim_production_durable` 方法，外部调用 E0599；
- 以 `TrustedHeadReference` 替代 witness 传参 E0308。

## 7. 阻断状态

`PRODUCTION_DURABLE_COMMIT_BLOCKED` 是唯一生产 durable 状态；无真实 durable backend、
无存储 ACK、无跨进程事务，pre_action_durable 的生产资格在 P20 全程阻断。
