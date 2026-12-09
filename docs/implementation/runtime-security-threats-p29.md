# P29 安全威胁模型（runtime-security-threats）

> INTERNAL DRAFT。20 个威胁，全部 MODEL_VERIFIED；T20 诚实声明进程内代码执行不可由模型防御。

## 1. 威胁分组

| ID 区间 | 攻击面 | 缓解 | 主要残余风险 |
|---|---|---|---|
| T01-T05 | 能力域与 provenance | 密封域/边界令牌、PCV-001..006、域旁表 | 无生产根、编译期隔离 |
| T06-T13 | 消费点重绑定 | 单一用途索引、PCV-013..020、三方 stream 检查 | 账本易失、草案词汇 |
| T14-T16 | commit target 新鲜度 | 事务/revision 钉绑、revalidate、幂等索引 | 模型字符串事务、内存索引 |
| T17-T18 | ACK 丢失与账本销毁 | 六态恢复、PCV-028/029 | 无 durable ACK 通道 |
| T19 | durable 过度声称 | PARTIAL 判定、PCV-030/TBV-027 | emergency_ro 历史 |
| T20 | 进程内任意代码执行 | 无模型内缓解 | OS/进程隔离在范围外 |

## 2. 关键攻击链与失败关闭

- 自造 TEST_ONLY registry+handle → 可跑测试模型，但任何提升尝试在 PCV-001/006 失败；
- 陈旧 handle（republish/撤销）→ 上下文构造即 PCV-008，无 append/fact/witness/admission 突变；
- 同 permit 两身份 → permit 指纹索引 PCV-019；同身份异材料 → PCV-024；
- target 跨事务/异修订/改材料 → revalidate PCV-021/022/023，事实数不增；
- 错误路径不留已确认授权事实：所有负例测试断言 stream 长度与账本大小不变。

## 3. 与历史威胁模型的关系

P28 的 20 威胁与 P27 T20 全部保留；P29 不重编号历史威胁，新威胁针对「消费点缺失强制」与「事实域不可追溯」两类 P28 残余风险。故障注入仍为确定性、单进程、无真实特权动作。

## 4. 证据

`p29_matrix::p29_threat_matrix`（20 行 7 字段）、`p29_matrix` 结构测试、oracle 全部 freeze_eligibility=BLOCKED、release probe 72 负例。
