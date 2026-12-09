# P28 操作级许可绑定（INV-P28-03，PAV-008..013，PC-01..12）

> INTERNAL DRAFT。源码：`stream.rs`、`repair_transaction.rs`、`repair.rs`、`recorder.rs`。

## 1. 三类操作各自的绑定合同（规范 §3.3）

| 操作 | 类别 | issuer | 绑定材料 |
|---|---|---|---|
| RepairBackfill | AUDIT_BACKFILL | repair ledger | proof_id、repair_operation_id、target_stream_identity、authority_revision |
| Correction | AUDIT_CORRECTION | `append_correction_authorized` | correction authority id、operation、target stream、revision |
| PreActionDurable | PRE_ACTION_DURABLE | recorder 准入路径 | admission permit id、protected action、stream identity、revision |

## 2. 统一校验点 `append_protected`

1. permit 类别 == 记录类别，否则 PAV-008（PC-01/02/03）；
2. 记录类别属于受保护集合，permit 不能反向用于通用类别；
3. **permit 绑定的 stream_identity == 当前 stream 的 identity_material**，否则 PAV-010（PC-05 外来 stream）；
4. 底层 head CAS/幂等/敏感词规则全部保留。

## 3. PC 反例映射

- PC-01 repair→correction、PC-02 correction→pre-action、PC-03 pre-action→repair：PAV-008；
- PC-04 permit A 用于记录 B：操作 id 绑定 + 记录指纹；
- PC-05 不同 stream：PAV-010；
- PC-06 同 proof 两个 repair 事务：P27 TBV-015 仍由 ledger proof_index 阻断；
- PC-09 旧修订重投：PAV-013（修订号密封在绑定中）；
- PC-10 ACK 丢失重投：幂等索引返回同一记录，PAV-025 纪律，不重新签发。

## 4. 通用路径不受影响（规范 §6.4）

`PRIMARY_EVIDENCE_PROJECTION`、测试 seed（SEED/OTHER/T）继续走通用 `append`；安全分类由闭合的内部类别合同决定，不做字符串前缀推断。

## 5. 证据

`protected_identity_matrix.rs` 8 项、`protected_permit.rs` 7 项；P28-F08..F13、T04..T07。残余：操作索引为易失内存；类别词汇非 wire 冻结。
