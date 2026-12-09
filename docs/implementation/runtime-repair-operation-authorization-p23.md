# P23 Repair 操作级授权

> **文档编号**：AF-REPAIR-AUTH-P23@1
> **日期**：2026-11-07
> **机器投影**：`repair-authorization.draft.json`
> **真实测试**：`tests/repair_retention.rs`、`tests/closure_recovery.rs`、oracle C 组（10）
> **纪律**：INV-P23-03——通用 verdict 不能授权具体 Repair 操作。

## 1. P22 遗留问题确认

`execute_repair` 仅检查 `authority_sufficient()` verdict，该 verdict 证明对象存在，
但不绑定 stream/run/evidence，可用于无关 repair。P23 确认旁路并关闭。

## 2. 密封操作证明

`RepairOperationContext` 绑定 11 字段：operation id、target stream identity、
security boundary、run/epoch、primary evidence identity、full-width evidence digest、
authority source/revision、required scope、operation intent digest。
`RepairAuthorityIssuer::issue_proof` 做完整性校验（SAV-010），产出密封 `RepairAuthorityProof`。

## 3. 旧入口封闭

`execute_repair`（verdict 版）恒定返回 `RepairOperationAuthorizationRequired`（AUV code SAV-010），
不追加任何记录。唯一成功路径 `execute_repair_authorized` 验证 stream 身份（SAV-012）、
evidence identity/digest 匹配、revision 非零（SAV-013），复用 append-only plan。

## 4. 十项授权前置与负例

primary evidence 已解析、authority 与任务匹配、operation/stream/run/scope 匹配、
revision 新鲜、head 前置、backfill key 无冲突、不创建 grant/policy/workflow fact。
负例：proof 跨操作（SAV-011）、跨 stream（SAV-012）、stale revision（SAV-013）、
evidence 不匹配、缺 evidence（AUV-013 仍由 plan_repair 保证）、UNKNOWN 改写拒绝；
所有拒绝路径零新 audit record。
