# P23 Store 权威来源（Store Authority Provenance）

> **文档编号**：AF-STORE-PROVENANCE-P23@1
> **日期**：2026-11-07
> **机器投影**：`store-authority.draft.json`、`store-lifecycle.draft.json`
> **真实测试**：`tests/store_authority_provenance.rs`（8）、oracle A 组（10）
> **纪律**：INV-P23-01——相同 label 不等于相同可信 Store Authority。

## 1. P22 缺口审计

P22 `AdmissionStoreIdentity::new(label)` 完全公开、可 Clone、有默认值；两个独立 store 可声明相同 label，
`ActionTransitionStore::with_identity` 信任调用方输入。结论：label 仅为命名，不是权威。

## 2. 四级信任分层

`StoreTrustLevel`：`STORE_LABEL_WELL_FORMED` → `STORE_INSTANCE_IDENTIFIED` →
`STORE_OWNERSHIP_RESOLVED` → `STORE_AUTHORITY_AND_GENERATION_VERIFIED`（唯一可做所有权判定）→
`PRODUCTION_STORE_AUTHORITY_BLOCKED`（无构造器）。

## 3. 物理实例身份

`StoreInstanceIdentity::new(label, discriminator)` 用确定性 frame hash 派生 64 hex 物理身份；
同 label 不同 discriminator 必然不同物理身份，同输入确定性复现。
`TestStoreAuthorityRegistry` 按物理身份（非 label）注册，未注册实例 resolve 仅到 InstanceIdentified（SAV-002）。

## 4. Generation 与生命周期

`StoreGeneration` 独立 newtype（区别于 ExecutionEpoch/RunOwnerGeneration）；
注册回退 generation 返回 SAV-004，handoff 推进单调。
8 态生命周期（Created→…→Retired）仅描述 store 所有权，不复制动作状态机。
恢复证据四级，最高仅 `TRUSTED_RECOVERY_SNAPSHOT_AVAILABLE`，durable 恢复 BLOCKED。

## 5. 不可声明的能力

普通调用方可构造 label，但不能：签发可消费 permit、注册有效 ownership、覆盖 ledger、
继承旧 generation、复活旧 owner permit。生产 Store 权威无跨进程信任根，保持阻断。
