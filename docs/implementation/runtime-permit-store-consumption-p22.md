# P22 Store 作用域 Permit 消费

> **文档编号**：AF-PERMIT-STORE-P22@1
> **日期**：2026-11-06
> **机器投影**：`permit-consumption.draft.json`
> **真实测试**：`tests/store_scoped_permit.rs`（7）、oracle C 组（10）
> **纪律**：INV-P22-02——permit 有效性取决于签发状态所有者，不能跨独立 Store 复用。

## 1. P21 缺口审计（14 问结论）

P21 permit 仅绑定 action/context，无 store 身份；两个独立 `ActionTransitionStore`
可接受同一 permit 的字段比对。P22 引入 `AdmissionStoreIdentity`（确定性 label，非随机）。

## 2. 真实调用图

| 角色 | 所有者 |
|---|---|
| Issuer | `MandatoryActionGate::admit`（写入所属 store） |
| State Owner | `ActionTransitionStore`（携带 identity） |
| Consumer | `consume_permit_for_start` / recorder |
| Consumption Registry | track permit_id + `ConsumptionLedger` |
| CAS Boundary | `ActionTransitionStore::cas` 单调 version |
| Recovery Owner | 同 store identity 下的 transition track |

## 3. 关键规则与诊断

- permit 新字段 `store_identity`，私有字段外部不可改（probe E0616）；
- 跨 store 消费：`consume_permit_for_start` 先比对 identity，不符返回 MGV-002（detail 含 CPC-006）；
- 双消费：track 已为 InvocationStarted 时 MGV-005（CPC-007）；
- `ConsumptionLedger::consume` 显式 foreign-store（CPC-006）与 double（CPC-007）；
- stale CAS：MGV-009；stale fence：CPC-011；context 改动：MGV-004。

## 4. 多实例测试

Gate/Store A 与 B、同 action id、同 context 不同 store、A 消费后提交 B、
两 consumer 竞争、ACK 丢失、旧 owner permit——全部在 `store_scoped_permit.rs` 覆盖。
模型声称仅 `STORE_SCOPED_CONSUMPTION_MODEL_VERIFIED`；
`DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED` 无构造路径。
