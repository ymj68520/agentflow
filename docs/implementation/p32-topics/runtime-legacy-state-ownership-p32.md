# P32 主题 2：Legacy 状态所有权

`consume_and_append` 保留 symbol 但受保护写返回 LSV-001（经 PCV 枚举跨族发射），不修改任一
参数；`pre_action_durable_permitted` 与 `append_correction_authorized` 改收
`&mut ProtectedAppendState`；recorder 删除自有 ledger；`publish_protected_append`/
`legacy_consume_and_append` 两个回拆 shim 已删除。legacy_dual_owner_success_entries=0。
