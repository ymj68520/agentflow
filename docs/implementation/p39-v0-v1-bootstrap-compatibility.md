# P39 V0/V1 Bootstrap Compatibility

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §5.2、§18.1(6)

## source

`bootstrap_current` 按帧 magic 分派：`AFP36LS1` 走 V1 解码与
`handle_from_v1_snapshot`，其余走 `recover_from_bytes` 的 V0 合同。

## previous_gap → implementation

V0 store 属于静态只读历史格式（§5.2）：受保护 V0 观察返回
`DURABLE_LEGACY_V0_WITHOUT_INDEX`，不创建 V1 索引、不返回写句柄、
不做隐式迁移（BOV-043/BOV-008 精确拒绝显式版本请求）。V1 观察
返回的句柄仍需独立 writer guard 才能提交。P33..P38 的历史字节
契约保持不变（门 sweep 31 入口全绿）。

## actual_test

`bo11..bo13`、`rg06`、`rg07`、门 31 Q-11/Q-12。

## evidence_level

LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED

## residual_blocker

V0 与 V1 的生产级迁移协议不在本阶段；任何自动升级仍被禁止。
