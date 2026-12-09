# P23 Consumption Ledger 所有权闭包

> **文档编号**：AF-LEDGER-OWNERSHIP-P23@1
> **日期**：2026-11-07
> **机器投影**：`consumption-ownership.draft.json`
> **真实测试**：`tests/store_scoped_permit.rs`、oracle B 组（10）
> **纪律**：INV-P23-02——permit 签发、ledger、CAS 与 transition 必须由同一受控状态权威解释。

## 1. 三类权威一致性

Permit Issuer Authority、Consumption Ledger Authority、Action Transition Owner
必须来自一致的受控上下文。P22 `ConsumptionLedger` 保留 CPC 诊断（CPC-006/007），
P23 增加 SAV 闭包词汇描述 store 权威边界，不重命名既有稳定码。

## 2. 单次消费规则

- 同 permit 同 store 仅消费一次，第二次 CPC-007/SAV-008；
- 跨 store 消费拒绝（foreign store，CPC-006/SAV-003）；
- 跨 generation 拒绝（SAV-004）；stale CAS（MGV-009）；stale fence（SAV-007）；
- ledger 与 action track 不一致拒绝（SAV-009）；ledger 丢失 fail-closed（SAV-006）。

## 3. 证据边界

允许：`STORE_AUTHORITY_MODEL_VERIFIED`、`LEDGER_OWNERSHIP_MODEL_VERIFIED`、
`SINGLE_PROCESS_CONSUMPTION_CONSISTENCY_VERIFIED`。
禁止：`DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED`、`PRODUCTION_DURABLE_LEDGER_VERIFIED`——
无跨进程权威存储，两个独立 store 不能凭相同 label 共享 ledger 结论。
