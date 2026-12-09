# p36-v0-compatibility

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 双格式边界（§4.4/§9.1）

| 项 | V0（P33，AFP33LS0） | V1（P36，AFP36LS1） |
|---|---|---|
| magic/version | `AFP33LS0` / version 0，字节不变 | `AFP36LS1` / version 1，独立识别 |
| 事务索引 | 无，快照头仅最近 tx 身份 | 嵌入 `DurableTransactionIndex` + 索引摘要 |
| 重放可证明性 | 不可证明（DTI-040） | 三决策 Absent/Replay/Conflict |
| 迁移 | 只读恢复，禁止原地改写 | 新沙箱或显式未来迁移（需另行批准） |
| 编解码器 | `durable/snapshot.rs` 零改动 | `durable/snapshot_v1.rs` 独立模块 |

V1 的 `is_v1_snapshot` 按带长度前缀的帧识别 magic（前 4 字节长度=8，
随后 8 字节 magic），避免把 V0 帧误判为 V1。

## 混合历史拒绝

- V1 `open` 遇到 V0 头 → `LegacyV0WithoutIndex`，不返回可写句柄。
- V1 `admit` 发现沙箱已存在指针 → DTI-039，防止把未知历史当完整索引。
- V1 头加载路径遇到 V0 代际文件 → DTI-039（混合历史拒绝）。
- 损坏历史永不触发空索引重建（DTI-043，TI-12/13）。

## 证据

- `ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit`；
- `integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history`
  （V0 magic 帧保留、legacy 恢复仍 Committed、V1 拒绝写入）；
- gate S-06/S-07/R-09；oracle H 组 16 案；
- P33/P35 的 V0 语料与投影在整个 P36 期间字节零改写（终态 MD5 复核）。
