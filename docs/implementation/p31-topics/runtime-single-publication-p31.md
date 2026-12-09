# P31 主题 2：单一权威发布（Single Publication）

`protected_transaction.rs` 的 `ProtectedAppendState::commit` 调用
`run_protected_append`：对聚合 `self.clone()` 一次，在候选上完成 append 与
stage_consumption，跨平面校验通过后执行唯一赋值
`*state = ProtectedAppendState { stream, ledger }`。stream、ledger、单次使用
索引、幂等索引因此同时可观察，与 `RepairTransactionLedger` 的
`*self = candidate` 同模式。兼容薄层 `publish_protected_append` 在聚合提交后再
无故障回拆，**不**被宣称为单聚合发布；panic/unwind 安全 UNVERIFIED（无 Drop/
catch_unwind）。机器披露见 `single-publication.draft.json`。
