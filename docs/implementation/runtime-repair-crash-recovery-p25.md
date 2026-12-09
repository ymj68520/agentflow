# P25 Repair 崩溃 / ACK / 重投递恢复（spec §6/§9）

> **文档编号**：AF-REPAIR-CRASH-P25@1
> **日期**：2026-11-07
> **机器投影**：`repair-recovery.draft.json`
> **真实测试**：`tests/repair_transaction.rs`、`tests/repair_issuer_provenance.rs`
> **纪律**：ACK 丢失只查询不重放；缺权威恢复证据时保持 UNKNOWN/BLOCKED。

## 1. RP 场景与处置

| RP | 场景 | 处置 / 诊断 |
|---|---|---|
| 01 | 发行后权威撤销 | prepare 重解析失败，零追加（SAV-010/FTV-011） |
| 02 | 发行后 head 变化 | FTV-012，零追加 |
| 03 | 消费登记前崩溃 | 无任何变更，clean state |
| 04 | 消费后、append 前故障 | R-A 候选丢弃，FTV-009 不可观测 |
| 05 | append 前 CAS/head 冲突 | prepare 拒绝 |
| 06 | append 已提交、ACK 丢失 | FTV-014，按 transaction id 查询 |
| 07 | ledger ACK 丢失 | FTV-015，缺可信 ledger 时 BLOCKED |
| 08 | 同 id 重投递 | 幂等返回原 seq |
| 09 | 同 id 不同 intent | FTV-013 冲突拒绝 |
| 10 | 同 proof 不同 repair | proof 单次使用登记拒绝（SAV-011） |
| 11 | 同 append 身份不同材料 | stream 幂等指纹拒绝 |
| 12 | OwnerGeneration 改变 | fence/generation 新鲜性拒绝 |
| 13 | head 已变仍提交旧 proof | FTV-012 |
| 14 | 恢复缺消费 ledger | FTV-015 |
| 15 | 恢复缺可信 stream | VOLATILE_STATE_LOST |
| 16 | 一侧已提交另一侧未知 | R-B 标记 + reconciliation |

## 2. 重验时序（spec §6.2）

权威、证据与 head 的重验全部在 proof consumption **之前**完成；R-A 事务
保证不会出现“ledger 永久记录已消费却无 repair 结果”。无法原子化的 R-B
场景使用显式 Pending/Recovery 状态而非沉默丢弃。

## 3. 三类恢复事实

1. Process-local Model Recovery：内存模型仍在，`recovery_view` 可查；
2. Test Snapshot Recovery：仅接受 TEST_ONLY 来源快照；
3. Production Durable Recovery：需要真实 durable storage、commit ACK 与
   fence 合同，P25 不可达。

内存后端完全销毁返回 `VOLATILE_STATE_LOST`，空 store 不得推断
`TRANSACTION_NOT_COMMITTED`，更不能声称 `DURABLE_RECOVERY_SUCCEEDED`
（FTV-020 守卫）。

## 4. 保证清单

无授权零追加、提交前失败无半事务、同身份重投递无第二条记录、冲突材料
拒绝、ACK 丢失只查询、UNKNOWN 不重写、Legal Hold 不绕过、correction/repair
继续只追加、audit 不驱动 reducer——全部由定向测试固定。
