# p36-physical-logical-commit-boundary

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 物理代际与逻辑事务的边界

P33/P35 的 V0 快照把“又写了一个 gen-N 物理文件”与“发生了一个新逻辑事务”
混为一谈：`LocalFileTransactionStorePrototype::commit_with_kernel_guard`
每次调用都使 generation +1，快照头只保留最近一个 `transaction_identity`。
tk09（同身份同材料两次提交）因此产生两个物理代际却没有任何逻辑事实增量；
tk10（同身份异材料）则让冲突重绑定静默通过。

P36 在 `durable/tx_index.rs` 与 `durable/tx_store.rs` 中显式分离四层身份：

1. 物理：`gen-N.snap` 单调文件版本，V0/V1 各自独立 magic。
2. 逻辑：`transaction_identity` 字符串，经 DTI-001/002 校验后成为索引键。
3. 事实：record idempotency key、permit fingerprint、operation id 三类
   受保护身份，按“候选集 − 头部集”求差，只登记本事务新增事实。
4. 回执：`frame_hash("p36.commit-receipt", store|tx|material|gen|rev)`，
   重放返回原回执，不签发新回执。

## 执法点

- Replay 分支在任何文件写入之前返回（`ti02`：generation 恒为 1）。
- Conflict 分支 DTI-010，指针与索引不变（`ti03`、`px03`）。
- 矩阵 F02/F11/F15 把“新 generation 冒充幂等返回”登记为不可达条件。

## 剩余边界

物理代际仍然是本地文件系统概念；它不证明外部系统的事务边界，
DTI-044 禁止把本地幂等提升为外部 exactly-once。
