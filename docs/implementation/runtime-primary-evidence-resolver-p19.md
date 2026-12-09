# Primary Evidence Authority Resolver（P19）

> **文档编号**：AF-RESOLVER-P19@1
> **日期**：2026-11-06
> **机器投影**：`runtime-audit-hardening/evidence-resolution.draft.json`
> **真实测试**：`af-audit-runtime/tests/evidence_resolver.rs`（9 测试）；oracle RES-01..06
> **纪律**：自证 digest 不产生权威；无跨进程 Authority Store，snapshot 显式 TEST_ONLY。

## 1. 四级证据状态（任务 §4.1）

| 级别 | Token | 含义 | 可否支持安全判定 |
|---|---|---|---|
| 1 | REFERENCE_WELL_FORMED | 引用结构合法（类型构造保证） | 否 |
| 2 | DIGEST_SELF_CONSISTENT | 自供材料与自供 digest 匹配 | 否 |
| 3 | AUTHORITATIVE_OBJECT_RESOLVED | 可信 snapshot 中存在真实对象 | 是（authority_sufficient） |
| 4 | AUTHORITY_AND_CONTEXT_VERIFIED | 对象 + run/epoch/scope 上下文均验证 | 是 |

`EvidenceResolutionLevel::authority_sufficient()` 仅对 3/4 级为真；修复路径 `require_resolved_evidence` 复用同一阈值。

## 2. Resolver 组成（任务 §4.2）

- `AuthoritySnapshot { marker: TEST_ONLY_AUTHORITY_SNAPSHOT, revision, objects }`：确定性内存权威表，
  marker 是唯一构造路径，无法被声称为跨进程生产 store；
- `AuthorityObject`：11 字段（kind/identity/crate/authority_source/revision/digest/run/epoch/scope/producer/state）；
- `EvidenceResolutionContext`：run_id、execution_epoch、owner_generation、required_scope、snapshot_revision；
- `SnapshotEvidenceResolver` 实现 `PrimaryEvidenceResolver` trait，只从 snapshot 取对象，绝不信任请求方来源字符串。

## 3. 检查链与稳定错误（任务 §4.3）

1. inventory 中存在该 evidence kind + source crate，否则 AHV-003；
2. RunAdmissionRecord 行保持 MISSING_PRIMARY_EVIDENCE_SOURCE，构造期即 AUV-002；
3. context.snapshot_revision 必须等于受信 revision，否则 AHV-007（stale）；
4. snapshot 中存在 (kind, identity) 对象，否则 AHV-003（自洽但无对象）；
5. 对象 source_crate 与引用一致，否则 AHV-004；
6. 对象 material digest 与引用 digest 一致，否则 AHV-005（自洽 ≠ 权威匹配）；
7. Revoked/Expired 对象 → AHV-007；
8. run_id/epoch 不符 → AHV-006；grant_scope 不符 → AHV-006；authority_source/producer 缺失 → AHV-004。

测试覆盖任务 §4.6 的 15 项要求：合法对象解析、对象不存在、identity 不匹配、digest 篡改、run/epoch/scope 不匹配、
stale revision、revoked/expired、unknown kind、RunAdmission 阻断、narrative 不可替代 evidence、EvidenceRef 不可替代 Grant（cross-plane AUV-002）、
低权限证据伪装（scope 检查）。

## 4. TOCTOU 与快照语义（任务 §5.4）

解析结论绑定 `snapshot_revision`；权威状态变化（吊销/过期/新版本）后旧 revision 失效（AHV-007），
动作启动前需要以当前 snapshot 重新解析；crash recovery 时旧结论可凭 revision 识别为过期。
本轮无跨进程可信 Authority Store，TOCTOU 的彻底消除属于后续 Durable Backend 前置条件。

## 5. Digest 类型纪律

全程沿用 P18 `INTERNAL_AUDIT_SHA256_DRAFT`；resolver 不产出 HashV1 DigestRef，不新增第 15 个正式 domain；
`reject_registered_domain_claim(RegisteredHashV1)` 仍返回 AUV-007。
