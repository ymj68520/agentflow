# P30 事务幂等与冲突（runtime-transaction-idempotency）

> INTERNAL DRAFT / NON-NORMATIVE。

## 1. 追加平面

- 同 append identity + 同材料：返回原 consumption，序列与 generation 不变。
- 同 identity + 异材料：`PermitReuseAcrossRecord`（TIV-006），legacy 面保留 PCV-024。
- 同 permit + 异 identity：单用途索引拒绝（TIV-007 / PCV-019）。
- ACK 丢失后重投：`CommitAckUnknown` 查询后同身份重投，序列保持 1。

## 2. 提交平面

- `protected_index` 键 `(stream, seq, append_identity)`：同键同 digest 幂等返回；
  digest 不同 → PCV-024。
- `transaction_index`：同事务身份不得开第二个保护事实；目标跨事务 → PCV-021。
- 两个索引与 fact/domain 同候选发布，不存在半开状态。

## 3. 存储平面

`InMemoryTransactionStateStore`：同事务同负载幂等（revision 不前进）；
同事务异负载 → `IdentityConflict`；过期 revision → `CasConflict`；
过期 owner fence → `FenceRejected`。所有冲突都是显式结果，无静默覆盖。

## 4. 禁止盲重试

provider UNKNOWN 不触发自动重试（TIV-027）；D-C outbox 保持独立于 journal，
UNKNOWN 需要显式调和证据。
