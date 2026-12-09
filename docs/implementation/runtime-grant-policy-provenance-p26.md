# P26 Grant / Policy 提交时权威来源（INV-P26-04）

> **文档编号**：AF-GRANT-POLICY-PROVENANCE-P26@1
> **日期**：2026-11-09
> **机器投影**：`grant-policy-authority.draft.json`
> **真实测试**：`tests/authority_freshness.rs`（grant 撤销/过期/收窄/缺源/快照不匹配）
> **纪律**：模拟撤销不等于运行时已验证；缺 Normative Source 时显式 BLOCKED。

## 1. P25 缺口

P25 `CommitAuthorityGuard` 只比较 store revision/fence/CAS，`policy_grant_reference`
仅是字符串字段。`AuthorityFreshnessFault::Af05/Af06/Af10` 是故障枚举，运行时
guard 不读取真实 grant/policy 对象，无法在提交点观察撤销或收窄。

## 2. 权威链路与绑定

完整链路 `PrimaryEvidenceRef → AuthoritySnapshot → Grant/Policy Object →
Proof → Gate → Commit` 在提交点的落点：

- 新增 `GrantAuthorityBinding`（evidence_kind、object_identity、object_revision、
  required_scope、snapshot_revision），作为 `CommitAuthorityExpectation` 的**必填**
  字段，无绑定无法构造 expectation；
- guard 增加 `AuthoritySnapshot` 入参，提交时调用 `snapshot.object(kind, id)` 实时查找。

## 3. 提交点五项实时检查

1. snapshot.revision 与绑定一致，否则 ECV-010（BLOCKED_MISSING_AUTHORITY_SOURCE）；
2. 对象存在，缺失即 ECV-007；
3. 对象状态：Revoked→ECV-008，Expired→ECV-009；
4. object.revision 与绑定一致，漂移→ECV-002；
5. object.grant_scope 覆盖 required_scope，收窄→ECV-009。

## 4. 模型边界（不冒充生产闭包）

所有对象来自 `AuthoritySnapshot`，其 `marker` 固定为
`TEST_ONLY_AUTHORITY_SNAPSHOT`，生产 Policy Authority Store 不存在。规范 §6 要求的
`BLOCKED_MISSING_AUTHORITY_SOURCE` 在无机器合同时由 ECV-010 表达；测试中的撤销
是对真实 snapshot 状态机的运行时验证（guard 实际读取 `object.state`），而非仅
枚举故障。跨进程/持久权威来源仍阻断，不自造生产存储。
