# P20 操作绑定权威证明（Authority Proof Binding）

> **文档编号**：AF-PROOF-BINDING-P20@1
> **日期**：2026-11-06
> **机器投影**：`authority-proof.draft.json`、`evidence-context.draft.json`
> **真实测试**：`tests/proof_binding.rs`（17）、`tests/evidence_context.rs`（7）、oracle A/E 组
> **纪律**：INV-P20-01——解析到权威对象不等于授权当前操作；全部类型 INTERNAL / NON-WIRE / NOT-FROZEN。

## 1. 两级权威词汇

P19 的四级 `EvidenceResolutionLevel`（证据解析）保持不变；P20 新增四级**操作授权**词汇
`OperationAuthorizationLevel`：

1. `OBJECT_EXISTENCE_VERIFIED`——权威对象存在；
2. `OBJECT_INTEGRITY_VERIFIED`——对象材料摘要匹配注册对象；
3. `AUTHORITY_CONTEXT_VERIFIED`——run/epoch/scope 上下文匹配；
4. `ACTION_AUTHORIZATION_VERIFIED`——额外绑定具体 action 与 exact intent（**唯一**可放行动作的级别）。

`action_authorized()` 仅对最高级返回 true；`AUTHORITATIVE_OBJECT_RESOLVED` 单独出现永远不能放行。

## 2. 调用关系（任务 §2 实测绘制）

```text
PrimaryEvidenceRef ──► AuthorityProofIssuer::issue
AuthorityProofContext ─┘            │
AuthoritySnapshot (P19, TEST_ONLY) ──┘
                                     │ 内部先调 SnapshotEvidenceResolver::resolve
                                     ▼
                          ActionBoundAuthorityProof（私有字段，无公开构造器）
                                     │
              check_replay（重放维度）   revalidate（动作前 TOCTOU 重验）
                                     │
                          ActionStartGate / ProofUseRegistry
```

## 3. AuthorityProofContext 的 13+2 字段

证据身份、权威对象身份、权威 revision、run/epoch、scope、action_id、exact intent digest、
operation kind、target resource、owner generation、policy/grant 引用、snapshot revision；
无机器来源的 `safety_overlay_reference` 与 `baseline_reference` 为 `Option`，
`unsourced_fields()` 显式返回 BLOCKED 字段名，禁止填入任意字符串。

## 4. 不可伪造性（INV-P20-01）

- `ActionBoundAuthorityProof` 全部字段私有，唯一签发路径是 `AuthorityProofIssuer::issue`；
- release 依赖方结构体字面量构造被 E0616 拒绝（release probe 实测）；
- 签发先经 P19 resolver，再做 action/intent/scope/fence 绑定，proof id 由完整绑定材料确定性派生；
- Rust 私有边界仅防误用，不防进程内任意代码执行或存储篡改（攻击模型显式记录）。

## 5. 重放防护（任务 §4.1，独立诊断）

| 越界维度 | 诊断 |
|---|---|
| 不同 action | PBV-003 |
| 不同 run / epoch | PBV-004 |
| 不同 scope / target / intent | PBV-005 |
| 权威 revision 过期或对象吊销 | PBV-006 |
| owner generation fence 移动 | PBV-007 |
| 无 resolver 来源 | PBV-001 / PBV-002 |

`ProofUseRegistry` 记录 proof→action 消费关系：同一 action 重投递可再次出示，
跨 action 消费返回 PBV-003。`ProofLifecycleCandidate` 比较签发时与启动时的
revision/grant/policy/overlay/owner 状态，不发明 wall-clock TTL。

## 6. TOCTOU 边界

支持的声称：`MODEL_REVISION_BINDING_VERIFIED`（确定性 revision 绑定）。
阻断的声称：`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`——跨进程权威存储不存在，
常量 `PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED` 固定该边界。

## 7. 证据上下文矩阵（任务 §8.2）

`EVIDENCE_CONTEXT_MATRIX` 11 行 × 13 属性，覆盖 P18 清单全部真实类型
（`ExactEffectIntent`、`PolicyDecision`、`EffectGrant`、`RunOwnershipRecord`、
`JournalWriterFence` 等）；`RunAdmissionRecord` 行所有绑定单元为 BLOCKED，
proof 资格为 INELIGIBLE；无单元取默认放行值。

## 8. 跨平面禁令

proof 不能签发 grant、不能扩大 delegation ceiling、不能创建 journal fact、
不能跳过 fence、不能清除 RecoveryBlock 或关闭 Incident（`reject_proof_escalation_claim`，
违例 PBV-002）；P8 `STILL_UNKNOWN` 不被任何 proof 路径改写。
