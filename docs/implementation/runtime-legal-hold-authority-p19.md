# Legal Hold Authority 与 Repair/Correction 加固（P19）

> **文档编号**：AF-HOLD-REPAIR-P19@1
> **日期**：2026-11-06
> **机器投影**：`authority-hardening.draft.json`、`incident-boundary.draft.json`
> **真实测试**：`repair_retention.rs`（6 测试）、`audit_hardening.rs`；oracle HOLD-01..03、REP-02
> **纪律**：字符串前缀不是权威；repair 不能成为绕过 Primary Authority 的后门。

## 1. Legal Hold：字符串即授权的消除（任务 §10）

P18 的 `place_hold(hold_id, "legal-hold-authority:…")` 任何调用者都能自造前缀。P19 引入：

- `HoldAuthorityCredential`（七字段）：authority_id、security_boundary、retention_scope、
  target_stream_category、operation（place/release）、revision、hold_state；
- `LegalHoldAuthorityResolver`：权威 identity → 已注册 credential 的内存解析器（TEST_ONLY 权威快照）；
- `LegalHoldAuthorityCandidate::place_hold/release_hold` 新签名要求 `(hold_id, &credential, &resolver, target_category)`。

四级状态（HoldRequestLevel）：HOLD_REQUEST_WELL_FORMED（结构校验 `validate_well_formed`）→
HOLD_AUTHORITY_RESOLVED（resolver 命中且完全相等）→ HOLD_SCOPE_VERIFIED（operation 与 target stream 匹配）→
HOLD_ACTION_AUTHORIZED（执行）。未注册 credential → AUV-015（投影同时记录 AHV-015 词汇）；
scope 不匹配/跨 security boundary → AUV-015；release 不存在的 hold → AUV-015。

保持的不变量：hold 是独立 authority object、不修改 audit record；search index/projection 重建不解除 hold；
correction/repair 不绕过 hold；cleanup 遇激活 hold 阻断。保留年限、辖区义务、WORM 认证、生产签名解除规则继续缺源。

## 2. Repair 权威门禁（任务 §11.1）

`execute_repair` 新增 `authority: &EvidenceAuthorityVerdict` 必选参数：

- `require_resolved_evidence` 要求 verdict 达到 AUTHORITATIVE_OBJECT_RESOLVED 以上且无 error，否则 AHV-016（包装为 AUV-013 兼容投影）；
- EvidenceRef 自检通过但权威解析失败时不能 repair；
- Missing Primary Evidence 不能由 narrative 补造（空 refs 仍在 plan 阶段 AUV-013 拒绝）；
- Repair 不重签 EffectGrant、不改 PolicyDecision、不把 STILL_UNKNOWN 变 NOT_APPLIED、不重写历史 seq、不修改 hash chain record；
- 重复 backfill 仍幂等（`newly_appended=false`）。

## 3. Correction 边界（任务 §11.2/§11.3）

Correction 仍是新追加的 AUDIT_CORRECTION 记录；原 record digest 测试比对不变；`authorized:` 上下文校验保留；
指向幽灵 seq/跨 stream 的 correction 被 AUV-014/AUV-004 拒绝。无 mutable shared reference、无 interior mutability、
无 clone 后绕过验证的路径——所有构造字段经 stream append 的 CAS 与 evidence 校验。

## 4. Incident Cause 三级（任务 §12.3）

`IncidentCauseLevel`：INCIDENT_OBSERVED → INCIDENT_CAUSE_UNVERIFIED（detect 默认，即使 evidence.sufficient=true）→
INCIDENT_CAUSE_VERIFIED（`verify_cause` 必须出示 authority-sufficient verdict，否则 AHV-016）。
格式合法的 EvidenceDigest 永不单独确认根因。

## 5. 与 P18 投影的关系

P18 `repair-retention.draft.json` 与 `incident-taxonomy.draft.json` 字节不变（仍由 audit-evidence 门禁校验）；
P19 新投影通过 `previous_draft` 字段引用 P18 目录，语义差异（credential 化、verdict 门禁、cause 三级）在本投影与本文件留痕，
不静默覆盖历史。
