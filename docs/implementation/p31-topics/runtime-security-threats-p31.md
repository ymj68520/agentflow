# P31 主题 11：安全威胁矩阵

`p31_matrix.rs` 给出 20 条威胁（旧入口旁路、双状态发布、panic 窗口、无 domain
witness、错误 domain、陈旧修订、外来 registry、owner 接管、事务冲突、ACK 丢失、
索引损坏、易失冒充持久、durable 过声称、进程内任意代码、TEST_ONLY 提升、冻结面
篡改、oracle 篡改、凭证跨事务、pre-action 先启动、release 门误开），每条带缓解与
真实诊断码，全部 MODEL_VERIFIED。32 条故障行含 release_entry/state_owner/
commit_boundary/mutation_stage/forbidden_transition/expected_diagnostic/
resulting_fact_set/recovery_verdict/test+oracle 引用。
