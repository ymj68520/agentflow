# p36-same-id-conflict

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 同一事务身份的两类重绑定（INV-P36-02/03）

| 场景 | 材料摘要 | authority revision | 裁定 | 诊断 |
|---|---|---|---|---|
| 同 tx + 同材料 + 同 revision | 相同 | 相同 | Replay，返回既有提交 | 无新代际（DTI-015 保留） |
| 同 tx + 异材料 | 不同 | 任意 | Conflict，拒绝 | DTI-010 |
| 同 tx + 同材料 + 异 revision | 相同 | 不同 | Conflict，拒绝 | DTI-010（TI-07） |
| 异 tx + 同 permit | 任意 | 任意 | 跨事务 permit 复用 | DTI-012 |

材料摘要来自规范载荷编码 `encode_payload` 后经
`frame_hash("p33.local-durable.payload", …)` 计算；stream label、record 集合、
consumed 映射任一变化都会改变摘要，因此 operation/stream 漂移（TI-05/06）
自然落入 DTI-010。

## 失败关闭的副作用边界

冲突路径在任何 temp 文件创建之前返回：

1. 锁内磁盘头读取与 V1 头加载；
2. 候选材料摘要计算；
3. 索引 lookup 命中 Conflict → 立即返回；
4. 不进入 `publish_locked`，指针、代际、索引全部不变。

证据：`ti03`、`ti05_06`、`ti07`、`ar07`、`px03`（独立进程）、
gate R-03 detail `CONFLICT_SUCCESS=0`、oracle tamper-04（隐藏冲突拒绝必须失败）。

## 与 V0 tk10 的关系

V0 的 tk10 让同身份异材料静默产生 gen-2；V1 不修改 V0 代码，而是在 V1 存储
入口拒绝，并对 V0 头沙箱返回 `LegacyV0WithoutIndex`，使同一仓库内两类语义
边界显式可审计。
