# P22 安全威胁模型

> **文档编号**：AF-THREAT-MODEL-P22@1
> **日期**：2026-11-06
> **机器投影**：`security-threats.draft.json`（P22-T01..T20，9 属性）
> **纪律**：显式声明不可防御能力；evidence_level 全部 MODEL_VERIFIED。

## 1. 威胁主题分布

| 主题 | Threat ids |
|---|---|
| 承诺截断/编码/版本 | T01-T03 |
| 事后重绑定 | T04 |
| Foreign store / permit 重用 | T05-T06 |
| Gate/Recorder/Machine 边界 | T07-T08 |
| 崩溃与 permit 消费 | T09-T10 |
| Stale owner | T11 |
| Legacy correction/hold/incident/repair | T12-T15 |
| 恢复事实混淆 / ACK | T16-T17 |
| Split-store / 生产冒充 | T18-T19 |
| 完全本地控制攻击者 | T20 |

## 2. 不可防御能力（强制声明）

1. **进程内任意代码执行**：可直接改写 `ActionTransitionStore`、`TestCommitAuthority`、
   `ConsumptionLedger` 内存；私有字段、CAS、密封类型只防误用，不防内存级篡改；
2. **跨进程存储篡改**：无 durable backend，无法证明跨进程线性化或持久 ACK；
3. **状态与可信引用同控**：本地 reference 与 chain 被同一攻击者重写时内部哈希无法检测
   （继承 P19 TRUST_BOUNDARY）；
4. **外部 Provider 不提供幂等保证**：外部效果 exactly-once 超出模型；
5. **签名/锚点**：无 KMS/HSM/External Anchor，密码学信任根缺失。

## 3. 与历史矩阵关系

P18 F01-F18、P19 P19-F01..F16、P20 P20-F01..F16、P21 T01..T16 全部保留；
P22-T01..T20 聚焦承诺闭包、store 作用域与事实分离，id 空间独立无碰撞。
每行 mitigation 均指向真实测试函数，residual_risk 逐行记录，无生产合规声称。
