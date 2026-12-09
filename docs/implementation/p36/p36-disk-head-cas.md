# p36-disk-head-cas

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 锁内权威磁盘头（INV-P36-04）

V1 提交序列（`durable/tx_store.rs`）：

1. guard 只做锁身份、store 身份与 epoch fence（修订 CAS 上移到 DTI 层）。
2. 持锁读取 `commit.pointer`：无指针即新鲜沙箱（gen 0）。
3. 内存代际与磁盘不一致 → DTI-017 `StaleMemoryGeneration`。
4. 调用方期望修订与磁盘修订不符 → 期望更旧 DTI-018，更新 DTI-024。
5. 加载 V1 头快照与索引，交叉验证后再做事务三决策。
6. 发布前第二次锁内读指针，任何移动 → DTI-019，放弃发布。
7. guard 身份再校验后才 rename 指针。

## 双句柄反例（DH 系列）

- `dh02/03/14`：A 推进到 gen2 后，B 的旧句柄提交被 DTI-017 拒绝，指针不动。
- `dh04`：`refresh_disk_head` 后携带旧 expected 仍被 DTI-018 拒绝。
- `dh05`：刷新后合法新事务在 gen3 成功。
- `dh07`：指针指向缺失快照 → DTI-021；`dh08`：损坏头 → Corrupted。
- `dh09/dh10`：旧 epoch / 异 store 守卫仍由 KLV-017/018 拦截。
- `dh16`：多次重开句柄提交，代际严格单调。

## 跨进程

`p36-tx-child` 独立进程只通过公开恢复路径获得句柄；`px04` 证明独立进程
携带旧期望修订时被磁盘权威拒绝（DTI-018），`px05` 刷新后成功。
oracle 中 46 个 RUNTIME_PROCESS 案例把该合同扩展到 32+ 独立进程轮次。

## 结构性保留码

DTI-019/020/023/024 是防御性保留码：当前诚实 API 不可达或由外层
KLV/更早的 DTI 执法，矩阵中以 STRUCTURAL + blocker 诚实标注，不虚标运行时。
