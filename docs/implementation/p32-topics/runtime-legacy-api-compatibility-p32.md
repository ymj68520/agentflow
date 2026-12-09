# P32 主题 1：Legacy API 兼容性

四级约束区分（详见 `p32-legacy-protected-api-compatibility-inventory.md`）：磁盘 oracle/
projection 是 FROZEN_MACHINE_ARTIFACT（不执行 Rust，不冻结签名）；历史成功断言是
HISTORICAL_TEST_EXPECTATION（可迁移）；双 `&mut` 受保护写入是 UNFROZEN_RUST_API（已收紧）；
未发现要求双所有者成功的 NORMATIVE_PUBLIC_CONTRACT。历史 JSON 字节零改动，FROZEN_CONTRACT_CONFLICT=0。
