# P22 恢复事实精化（Recovery Fact Refinement）

> **文档编号**：AF-RECOVERY-FACTS-P22@1
> **日期**：2026-11-06
> **机器投影**：`recovery-classification.draft.json`
> **真实测试**：`tests/closure_recovery.rs`、oracle F 组（10）
> **纪律**：INV-P22-04——审计提交、准入、启动、结果是不同事实，不能无证据互推。

## 1. 四平面 16 状态

| 平面 | 状态 |
|---|---|
| Audit Persistence | NOT_APPENDED / APPEND_STAGED / COMMITTED_IN_MODEL / COMMIT_ACK_UNKNOWN |
| Admission | NOT_REQUESTED / PREPARED / COMMITTED_IN_MODEL / STATE_UNKNOWN |
| Invocation | NOT_STARTED / START_RECORDED_IN_MODEL / MAY_HAVE_OCCURRED / STATE_UNKNOWN |
| Outcome | NOT_OBSERVED / UNKNOWN / CONFIRMED / RECONCILIATION_REQUIRED |

`RecoveryFacts::require_distinct_facts` 强制：audit committed + admission 未请求时
不得存在 invocation 事实（CPC-016）；UNKNOWN outcome 不得静默降级为 NOT_STARTED（CPC-018）。

## 2. P21 C07 修正

P21 将 C07（audit committed、witness 未签发）归为 `START_COMMITTED_IN_MODEL`，过强。
P22 精化语义：该状态只支持 **AUDIT_COMMITTED_IN_MODEL + ADMISSION_NOT_YET_VERIFIED**，
无独立 admission/start 事实时不得推断动作已启动。P21 历史投影字节不动，P22 新增精化投影
（old_classification / new_factual_components / semantic_difference 字段在投影层表达）。

## 3. ACK 来源分类（6 类，不再共用恢复态）

| ACK | 丢失恢复分类 |
|---|---|
| Audit Append | RETRY_APPEND_IDEMPOTENT |
| Audit Commit | QUERY_COMMIT_FACT |
| Admission Commit | QUERY_ADMISSION_STATE |
| Action Start | START_COMMITTED_IN_MODEL |
| Provider Invocation | OUTCOME_UNKNOWN_RECONCILE |
| Outcome | OUTCOME_UNKNOWN_RECONCILE |

UNKNOWN 纪律：不可观察 ≠ 未发生；五类 ACK 丢失均不得推断对应事实未发生，
owner takeover 不能凭本地空状态推断未执行（CPC-017 类型混淆守卫）。

## 4. P22-C01..C24 与历史不碰撞

P21 `C01-C18` 保留；P22 独立编号空间，每个故障点 12 属性
（fault_id/precondition/input/state_owner/fault_point/committed_facts/unknown_facts/
forbidden_transition/expected_diagnostic/recovery_requirement/test_reference/oracle_reference），
全部确定性注入，无 sleep/网络/随机。
