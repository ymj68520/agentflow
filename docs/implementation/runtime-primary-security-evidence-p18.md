# Primary Security Evidence 来源审计与引用纪律（P18）

> **文档编号**：AF-PRIMARY-EVIDENCE-P18@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-audit-evidence/evidence-inventory.draft.json`
> **纪律**：Audit 只引用 Primary Evidence，不复制其业务字段、不签发 Grant、不补齐缺源。

## 1. Evidence Source Inventory（任务 §4.2，十二属性）

| Evidence | Source Crate / Type | Authority Plane | Durability | Blocking Gap |
|---|---|---|---|---|
| EffectIntent | af-effect-runtime / `intent::ExactEffectIntent` | AUTHORIZATION | INTERNAL_EVIDENCE_OBSERVED | none |
| PolicyDecision | af-effect-runtime / `policy::PolicyDecision` | AUTHORIZATION | COMMITTED_IN_MODEL | 无生产 PDP |
| DelegationGrant | af-effect-runtime / `authority::DelegationGrant` | AUTHORIZATION | OBSERVED | none |
| ObligationEvidence | af-effect-runtime / `policy::ObligationEvidence` | AUTHORIZATION | OBSERVED | none |
| EffectGrant | af-effect-runtime / `grant::EffectGrant` | EXECUTION_SECURITY | COMMITTED_IN_MODEL | none |
| ProviderDispatchRecord | af-effect-runtime / `dispatch::ProviderDispatchRecord` | EXECUTION_SECURITY | COMMITTED_IN_MODEL | none |
| EffectReceipt | af-effect-runtime / `receipt::EffectReceipt`（含 STILL_UNKNOWN） | EXECUTION_SECURITY | COMMITTED_IN_MODEL | none |
| RunOwnership/Fence | af-durability / `RunOwnershipRecord`、`JournalWriterFence`；af-coordination-runtime / `Takeover` | COORDINATION | COMMITTED_IN_MODEL | 无跨进程 durable storage |
| ResourceHandle | af-effect-runtime / `resource::ResourceHandle` | EXECUTION_SECURITY | OBSERVED | none |
| Budget/Usage | af-effect-runtime / `budget::{Reservation, UsageEvidence}` | ACCOUNTING | OBSERVED | none |
| **RunAdmissionRecord** | **(none)/(unmaterialized)** | ADMISSION | — | **MISSING_PRIMARY_EVIDENCE_SOURCE** |

`inventory_integrity()` 可执行断言：恰好 1 个缺源行、0 个 durable-verified 声称。

## 2. PrimaryEvidenceRef 引用纪律（任务 §4.3）

- 类型只含 `evidence_kind/source_crate/identity_reference/evidence_digest`，无任何授权方法；
- Unknown evidence type 与缺源行返回 AUV-002；digest 不匹配返回 AUV-006；
- 引用不能冒充 EffectGrant，Audit Record 不能冒充 PolicyDecision（AUV-002 与 cross-plane 守卫）；
- 证据缺失不能被 narrative 自动补齐：空引用在 stream append 与 projection input 两处被拒；
- 来源权威与完整性分别验证（inventory 行 + digest 校验分离）；
- Raw Credential/Bearer Token/Secret 等经 `screen_sensitive` 拦截（SENSITIVE_MARKERS 五类）。

## 3. 持久性三级（任务 §4.4）

`INTERNAL_EVIDENCE_OBSERVED` → `PRIMARY_EVIDENCE_COMMITTED_IN_MODEL`（clone-and-swap 模型事务）→
`PRIMARY_EVIDENCE_DURABLE_VERIFIED`。第三级在 P18 无任何构造路径；进程内提交不被当作跨进程 durable commit，
`pre_action_durable` 的真实资格因此保持 BLOCKED。

## 4. 权威平面不可替代

v6 §24.20 七层（Canonical Journal / Primary Security Evidence / Audit / Trace / Incident / Provenance /
Usage Ledger）在本 crate 中由模块边界强制：`af-audit-runtime` 只依赖 `af-core`，对 journal/reducer/policy/grant
无反向依赖，依赖方向为 Primary Producers → Evidence References → Recorder/Projection → Query/Integrity。
