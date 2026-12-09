# P22 Legacy 权威闭包

> **文档编号**：AF-LEGACY-AUTHORITY-P22@1
> **日期**：2026-11-06
> **机器投影**：`legacy-authority.draft.json`
> **真实测试**：`tests/closure_recovery.rs`、`repair_retention.rs`、oracle E 组（10）
> **纪律**：INV-P22-03——字符串、通用布尔 verdict、自注册对象均不能单独授权。

## 1. Correction（LEGACY_CORRECTION_BYPASS_CONFIRMED → CLOSED）

P21 `append_correction` 仅凭 `authorized:` 前缀即可向真实 stream 追加（旁路确认）。
P22 将其改为**恒定失败**（AUV-014，detail 标 CPC-012），不修改任何状态；
唯一成功路径 `issue_correction_authority` + `append_correction_authorized`
（stream/seq/evidence 三绑定，PBV-017 守卫）。4 处成功调用全部迁移。

## 2. Legal Hold 自注册风险

调用方可自建 `LegalHoldAuthorityResolver` 并注册 credential——这是 TEST_ONLY 模型能力，
不产生生产权威（CPC-013 语义）。生产路径无跨进程 Authority Store，保持 BLOCKED。
操作隔离仍由 `issue_hold_operation` 保证：place≠release（PBV-016）、hold A≠hold B、
stale revision（PBV-006）、跨 security boundary 拒绝。

## 3. Incident Cause

`verify_cause(verdict)` P21 已恒定 MGV-016；P22 在闭包词汇中记为 CPC-014。
仅 `bind_incident_cause`（incident/evidence/source/run/epoch/digest 六绑定）
+ `verify_cause_bound` 可确认根因；incident 不产生 workflow failure、不碰 reducer。

## 4. Repair

`execute_repair` 保留 authority-sufficient verdict 守卫（AHV-016，闭包映射 CPC-015）；
格式合法但仅 self-consistent 的 ref 不能 backfill；不签发 grant、不改 PolicyDecision、
不改写 STILL_UNKNOWN；backfill 幂等。操作上下文绑定的 repair 授权列入后续输入。

## 5. 权威入口矩阵（四类）

LEGAL_HOLD / AUDIT_CORRECTION / AUDIT_REPAIR / INCIDENT_CAUSE_VERIFICATION
逐类记录 legacy_entry、required_authority、operation_binding、state_mutation、
release_reachability、bypass_status、negative_test（见投影 8 属性）。
