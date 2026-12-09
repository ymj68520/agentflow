# p36-ack-unknown-recovery

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 独立证据维度（§6.1）

V1 不把 ACK 可观察性当作提交事实：索引条目持久化原始 `ack_stage`
（`LOCAL_COMMIT_ACK_RETURNED` 或 `ACK_LOST_AFTER_LOCAL_COMMIT`），
恢复查询只认持久索引。

## AR-01..AR-12 合同

| 阶段 | 故障点 | 观察 | 恢复 |
|---|---|---|---|
| AR-01 候选已写指针未发 | BeforePointerRename | tmp 候选存在，无指针 | PreparedOnly；owner 验证清理后可重新评估 |
| AR-02 代际已发指针未发 | BeforePointerWrite | 孤儿 gen-N.snap | NotCommitted/PreparedOnly，孤儿不晋升 |
| AR-03 指针已发目录同步故障 | FinalDirSyncFailure | 指针存在 | 本地 CommittedV1；真实崩溃语义不声称 |
| AR-04 全同步 ACK 丢失 | AckLoss | ACK_LOST 阶段持久化 | 查询 Found，重放返回原 ACK 阶段 |
| AR-05 客户端失忆 | 重开 | 完整句柄重建 | 查询返回原回执身份 |
| AR-06/07 重放/冲突 | 同 tx 同/异材料 | Replay / DTI-010 | 无新事实 |
| AR-08/09 索引损坏 | 截断/翻转 | Corrupted | 不返回 handle，不伪造空索引 |
| AR-10 接管后查询 | 新句柄 | 原事实存活 | 回执身份一致 |
| AR-11 provider UNKNOWN | 无生产 ACK 类型 | 令牌无 PRODUCTION/EOS 子串 | HistoryUnknown |
| AR-12 旧回执 | 重开比对 | 材料摘要/回执逐字相等 | 漂移不可匹配 |

## 禁止推断

`ACK_MISSING => NOT_APPLIED`、`POINTER_EXISTS => VALID_TRANSACTION`、
`LOCK_RELEASED => SAFE_TO_RETRY` 在 V1 路径无分支；未知身份查询返回
`HistoryUnknown`（DTI-025 保留为结构诊断），gate R-11 与 oracle E/J 组
维持该机器证据。
