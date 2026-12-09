# P24 强制 Store Authority 接入（INV-P24-01）

> **文档编号**：AF-STORE-ENFORCEMENT-P24@1
> **日期**：2026-11-07
> **机器投影**：`store-enforcement.draft.json`
> **真实测试**：`tests/store_enforcement.rs`、`tests/mandatory_gate.rs`、
> `tests/admission_atomicity.rs`、`tests/store_scoped_permit.rs`
> **纪律**：只有 registry 当前签发的密封 token 能支撑准入；确定性 digest 不是权威。

## 1. 源码审计事实（P23 遗留缺口）

P23 的 `TestStoreAuthorityRegistry` 能解析 store 身份，但
`MandatoryActionGate::admit`、`ActionTransitionStore::cas` 与
`consume_permit_for_start` 都不强制 registry 结果；调用方仅凭
`AdmissionStoreIdentity` 标签字符串即可驱动敏感变更。P24 把解析结果变成
强制前置条件。

## 2. 密封类型与签发链

```text
register(instance, generation)
  └─ issue_ownership_token(...) → StoreOwnershipToken（密封，含唯一 ledger_owner_id）
       └─ admission_context(token) → VerifiedStoreOwnershipContext（仅当前 token 可换）
            └─ registry.verify_admission(context, store, fence)
                 └─ MandatoryActionGate（步骤 0，先于 UNKNOWN/策略/证据检查）
```

- `StoreOwnershipToken` / `VerifiedStoreOwnershipContext` /
  `StoreOwnershipBindingView` 全部私有字段，release dependent 无法字面量构造
  （probe E0451/E0616/E0624）。
- 每次签发都经 `frame_hash` 生成唯一 `ledger_owner_id`；同一确定性身份再次
  签发会使旧 token 失效（handoff 语义）。
- `StoreGeneration` 元组字段私有化，外部只能 `from_raw`/`initial`/`advance`。

## 3. 同 label/discriminator 反例（spec §3.3）

`StoreInstanceIdentity::new("lab","same")` 两次构造得到相同 64-hex 身份，但：

1. 两次 `issue_ownership_token` 得到不同 `ledger_owner_id`；
2. 旧 token 的 `admission_context` 返回 AEV-005；
3. 用 B 的 context 校验 A 的绑定 store 返回 AEV-005；
4. 未注册实例不能签发 token（SAV-002，detail 带 AEV-001）。

即相同 digest 不自动共享消费台账、状态所有权或恢复资格。

## 4. 失败关闭矩阵

| 条件 | 诊断 |
|---|---|
| 未绑定 store 的 CAS/消费 | MGV-002，detail 含 AEV-001 |
| 同 digest 冒认共同所有权 | AEV-002 |
| 权威来源不匹配 | AEV-003 |
| generation 过期 | AEV-004 |
| ledger owner 不一致 | AEV-005 |
| run-owner fence 不匹配 | AEV-006 |
| TEST_ONLY 冒充生产 | AEV-007，`PRODUCTION_STORE_AUTHORITY_BLOCKED` 无构造路径 |

支持的唯一一致性声明是
`SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED`；分布式单次使用仍被阻断。

## 5. 调用点迁移

所有 `MandatoryAdmissionRequest` 字面量新增 `authority_registry` 与
`store_authority` 两个必填字段；共享 fixture（`tests/common/mod.rs`、
`runtime_p21_support.rs`）统一经 registry 注册、token 签发、store 绑定后
再走门禁，未引入平行启动入口。
