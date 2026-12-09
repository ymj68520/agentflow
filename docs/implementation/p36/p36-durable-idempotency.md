# p36-durable-idempotency

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 持久幂等合同（INV-P36-02）

`DurableTransactionIndex::lookup(tx, material)` 给出三决策：

| 决策 | 条件 | 行为 | 诊断 |
|---|---|---|---|
| Absent | 索引无该事务 | 评估并发布新代际 | — |
| Replay | 同事务 + 同材料摘要 + 同 authority revision | 返回既有条目，零文件副作用 | DTI-015 保留码 |
| Conflict | 同事务 + 异材料，或 authority 漂移 | 拒绝，指针/索引不变 | DTI-010 |

材料摘要与 V0 共用 `PAYLOAD_DIGEST_TAG = "p33.local-durable.payload"`，
因此同一 `ProtectedAppendState` 在 V0/V1 下材料摘要逐字节可比。

## 跨事务 permit 防护（DTI-012）

内存 `ProtectedAppendState` 已由 TIV 拒绝 permit 跨事务复用；V1 索引在恢复后
仅凭持久 payload 再次执法：`detect_cross_transaction_permit_reuse` 扫描既有
条目的 permit 列表。单测 `cross_transaction_permit_reuse_is_dti_012` 证明
该防线在无内存 ledger 时仍可表达。

## 证据

- 集成：`ti02`（无新事实）、`ti08`（ACK 丢失后重放）、`ti09`（重开后重放）、
  `dh11`（既有事务返回原逻辑结果）、`px02/px07`（跨进程/SIGKILL 后重放）。
- Gate：R-02 detail `DUPLICATE_FACT=0`，决定性字段
  `same_tx_same_material_duplicate_facts = 0`。
- Oracle：B 组 20 案、F 组 24 进程案，篡改 tamper-02/04 必须失败关闭。
