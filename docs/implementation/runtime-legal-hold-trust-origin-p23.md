# P23 Legal Hold 信任来源闭包

> **文档编号**：AF-HOLD-TRUST-P23@1
> **日期**：2026-11-07
> **机器投影**：`legal-hold-trust.draft.json`
> **真实测试**：`tests/repair_retention.rs`、oracle D 组（6）
> **纪律**：自注册 credential 不产生生产 Hold 权威。

## 1. Trust Origin 四级

`CALLER_SUPPLIED_HOLD_CREDENTIAL` → `TEST_REGISTRY_RESOLVED` →
`TRUSTED_AUTHORITY_SOURCE_RESOLVED` → `HOLD_OPERATION_AUTHORIZED`。
等级不能靠字符串格式、marker 或单次自注册跨越。

## 2. 测试与 Release 隔离

普通 release 依赖方不能自建可信 registry：`LegalHoldAuthorityResolver` 注册的只是
TEST_ONLY 模型能力，投影显式标注；production hold 无跨进程权威来源，状态 BLOCKED（SAV-014 语义）。
测试 registry 只能发 TEST_ONLY 结论，不能发 `PRODUCTION_STORE_AUTHORITY_VERIFIED`。

## 3. 既有不变量保持

Place/Release 操作 proof 分离（PBV-016）、hold A≠hold B（PBV-016）、
security boundary 分离（AUV-015）、stale revision（PBV-006）、
index rebuild 不解除 hold、repair/correction 不绕过 hold、hold 不修改 journal、
hold 是独立 authority object。跨 scope 使用 proof 返回 SAV-015。
