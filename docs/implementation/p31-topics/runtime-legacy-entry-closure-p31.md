# P31 主题 12：旧入口闭包与受限成功

受冻结门禁约束，`consume_and_append`/recorder/correction 的双 `&mut` 公开签名不
能在不破坏 P18–P30 合同的情况下收紧或禁用。P31 采用授权允许的第二处置：保留接口
但令其内部克隆进临时 `ProtectedAppendState`、跑同一单 swap 算法、再无故障回拆，
并把 `LEGACY_TWO_REF_PUBLICATION_STATUS` 机器钉为 RESTRICTED_SUCCESS_PARTIAL。
校验器在 `single_publication_fully_closed_across_all_entries=false` 上断言，越标
完整闭合即门禁失败。未来迁移（聚合持有 + `#[deprecated]` + 下阶段移除）需独立授权。
