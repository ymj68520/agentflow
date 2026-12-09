# P32 主题 3：受保护聚合迁移

所有受保护成功写入收敛到 `ProtectedAppendState::commit`（一次克隆、一次 `*state=...` 交换）。
测试夹具（common/mod.rs、runtime_p21_support、各 oracle）在测试脚手架内聚合提交后再物化回
测试 stream；这是 pub(crate)/test-only 脚手架，不是 release 成功路径，不重新打开双所有者入口。
