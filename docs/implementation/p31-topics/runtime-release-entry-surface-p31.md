# P31 主题 1：Release 可达入口表面

全部受保护成功入口的处置见 `p31-release-transaction-entry-inventory.md`（17 项）。
本主题固定结论：主边界 `ProtectedAppendState`（pub，单次聚合交换）与协调器为
SINGLE_SWAP_MODEL_VERIFIED；`consume_and_append`、`pre_action_durable_permitted`、
`append_correction_authorized` 三个 pub 成功入口收敛到同一 `run_protected_append`
算法但以 RESTRICTED_SUCCESS_PARTIAL 回写两个外部所有者；机械 `append_protected` 为
pub(crate) 且只作用于候选；通用 `append` 对受保护类别 TBV-018 拒绝。无未解释的受
保护成功入口（投影 `unexplained_protected_success_entries=0`）。
