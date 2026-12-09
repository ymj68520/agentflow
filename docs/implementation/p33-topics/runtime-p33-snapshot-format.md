# P33 主题 3：Snapshot V0 格式

`LocalDurableSnapshotV0`：magic `AFP33LS0` + version 0 + store/generation/owner/fence/transaction/revision +
长度前缀 payload + SHA-256（非 HashV1，仅完整性）。确定性 u32-be 长度前缀、BTree 序、无 unsafe/transmute/Debug。
magic/version/length/digest/trailing-field 异常分别 DLV-007/008/011/012/014，截断 DLV-013。
