# P24 跨平面事务兼容性（P5/P8/P9，spec §15）

> **文档编号**：AF-TRANSACTION-COMPAT-P24@1
> **日期**：2026-11-07
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：`tests/cross_plane.rs`、`tests/da_transaction.rs`、
> `tests/static_surface.rs`、全工作区 1646 passed/0 failed
> **纪律**：audit 不替代 policy/evidence；事务不新增 journal 事件或 opcode。

## 1. P8 Effect 平面

- `EffectIntent`/`PolicyDecision`/`DelegationGrant`/`EffectReceipt` 类型未改；
- proof 仍是对 `EffectGrant` 证据的解析结果，repair/backfill 不签发 grant；
- commit 不等于 dispatch：D-A 事务提交后没有外部调用，provider 不确定性仍由
  AEV-023 与 SAV-020 阻断；
- UNKNOWN receipt 不能被 audit 重写，`ObservedReality::StillUnknown` 保持。

## 2. P9 Run Ownership 平面

- `StoreGeneration` 与 run-owner generation 是两个类型，门禁同时校验
  store generation（AEV-004）与 owner fence（AEV-006）；
- owner takeover 后旧 fence 的写者在事务入口被拒（TX11），UNKNOWN 不被清除；
- 新 owner 必须重新解析 revision/fence，P21 takeover 恢复分类不变。

## 3. P5 审计/Journal 平面

- 冻结词汇保持：22 journal events、11 commands、13 opcodes、5 decisions；
- `AuditSeq` 与 journal seq 命名空间仍不可转换（`cross_plane` link D/E）；
- 事务状态是模型内部枚举，不产生 journal 事件，outbox 不是第二本 journal；
- audit record 不能作为 effect 权威，AUV-002/AUV-017 与跨平面守卫全部保留。

## 4. 证据引用与四平面事实

D-A 提交把 audit binding reference、proof id、permit id 记录在
`CommittedModelTransaction`；ACK 丢失时 audit/admission/invocation/outcome
仍是四个独立事实平面，`TransactionRecoveryView` 逐平面返回而不是相互推断。

## 5. 回归证据

- `cross_plane.rs` 五个 link 测试全绿；
- 第 16 门禁校验冻结词汇与 P17 `applied == false`；
- `inventory_integrity()` 保持 1 个 missing source、0 个 durable 声明；
- ABI 775、SpecificationId 74、rules 531 等冻结计数在全量测试中未变。
