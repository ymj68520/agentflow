# P20 Hold / Correction / Incident 操作级证明绑定

> **文档编号**：AF-PROOF-LEGAL-P20@1
> **日期**：2026-11-06
> **机器投影**：`authority-proof.draft.json`、`cross-plane-proof.draft.json`
> **真实测试**：`tests/hold_incident_binding.rs`（7）、oracle G 组（6）
> **纪律**：place/release 是不同授权；correction 绑定 stream+seq+evidence；
> incident cause 必须身份匹配。历史仍只追加、不改写。

## 1. Legal Hold 操作证明（任务 §11.1）

新增密封类型 `HoldOperationProof`（私有字段，`issue_hold_operation` 唯一构造路径）：

- 绑定 hold_id、authority_id、security boundary、retention scope、target stream category、
  operation（place/release）、revision、hold state；
- P19 credential/resolver 校验保留；额外要求 revision == 当前权威 revision，否则 PBV-006；
- `place_hold_authorized`/`release_hold_authorized` 双重核对 operation 与 hold_id：
  place 证明用于 release → PBV-016；hold A 证明用于 hold B → PBV-016；
- owner 接管不产生任何 hold 授权：新 candidate 仍须出示自己的解析证明；
- P19 `place_hold`/`release_hold` 字符串 credential 路径保留，P20 路径为结构化授权路径。

## 2. Correction 结构化授权（任务 §11.2）

- 新增 `CorrectionAuthority`（私有字段），`issue_correction_authority` 校验目标 seq 存在、
  revision 非零、evidence 身份具体；
- `append_correction_authorized` 绑定 stream 身份材料、target seq、evidence 身份三者；
  跨 stream 复用 → PBV-017；
- P19 `authorized:` 字符串前缀降级为**格式辅助条件**，不再是充分授权；
  旧 `append_correction` 行为保留（缺前缀仍 AUV-014），迁移路径显式可审查；
- correction 仍是新追加记录，原记录与链摘要不变（AHV-017/AUV-014 守卫保留）。

## 3. Incident Cause 身份绑定（任务 §11.3）

- 新增 `IncidentCauseBinding`（私有字段，`bind_incident_cause` 唯一构造）：
  绑定 incident 身份、cause evidence 身份与摘要、source authority、run/epoch，
  并要求 authority-sufficient 的 verdict，否则 PBV-018；
- `IncidentRecord::verify_cause_bound` 核对 evidence source 与 digest：
  通用 `authority_sufficient=true` 不能验证任意 incident，身份不符 → PBV-018；
- P19 `verify_cause(verdict)` 保留；六平面分类与 OPERATIONAL_GATE_HALTED 默认行为不变。

## 4. 矩阵与 oracle 对应

- P20-F14（hold proof 跨操作）↔ HOLD-01/02/03；
- P20-F15（incident cause 身份）↔ HOLD-05/06；
- correction 跨 stream ↔ HOLD-04（PBV-017）。

## 5. 历史不可变与独立权威

Legal Hold 仍是独立权威对象，存活于索引/投影重建；repair 仍只追加 backfill；
audit 不签发 grant、不驱动 reducer、不合成 failure；所有新授权类型均为
INTERNAL / NON-WIRE / NOT-FROZEN，无 AFIDL/ABI/domain 分配。
