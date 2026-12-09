# P29 操作绑定消费（runtime-operation-consumption）

> INTERNAL DRAFT。对应 INV-P29-02/03，所有强制语义在消费点生效，签发点密封不再是唯一防线。

## 1. 来源与差距

P28 的 `append_protected` 仅检查类别（PAV-008）与 stream（PAV-010）；操作 id、权威引用、修订、材料、run/epoch 在消费点无强制。审计反例证实：同类别异操作、旧修订 permit、同一 permit 两次写入均可成功（GAP-1/2/3）。

## 2. 实现（`consumption.rs`）

- `record_material_fingerprint`：对 record_type/evidence/narrative/idempotency 求确定性指纹（内部 draft hash frame，非新 HashV1 domain）。
- `ProtectedAppendRequest`：类型化操作身份，禁止从 narrative 字符串解析授权字段。
- `PermitConsumptionLedger::verify` 纯函数校验顺序：域解析 → 操作枚举/类别（PCV-013/014）→ 操作 id（PCV-013）→ append 身份（PCV-019）→ 权威引用（PCV-010）/proof（PCV-015）→ 三方 stream（PCV-020）→ 修订新鲜度（PCV-017）→ head CAS（PCV-020）→ run/epoch（PCV-018）→ 材料指纹（PCV-016）。
- `consume_and_append`：域先行，随后 permit 指纹单一用途索引（PCV-019）与 append 身份幂等/冲突（PCV-024），最后全量 `verify_with_domain` 与机械追加；机械 `AuditStream::append_protected` 收为 pub(crate) 作为纵深防御。
- 相同身份+相同材料返回既有 consumption，不产生第二条记录。

## 3. 测试与证据

- `operation_consumption`（12）：happy path、PCV-010/013/015/016/017/018/019/020、幂等重投、六态恢复。
- `rebind_matrix`（16）：OB-01..OB-16 每个反例断言稳定诊断与零新增突变；OB-15 明确 store generation 仍属 P24 所有者平面。
- `repair_transaction` 在单一 aggregate swap 前调用纯 `verify`，proof 索引继续承担 proof 级单一用途。

## 4. 剩余阻断

账本是易失内存：销毁后只能报告 VOLATILE_STATE_LOST；durable 单一用途与跨进程线性化未实现；操作词汇为内部草案。
