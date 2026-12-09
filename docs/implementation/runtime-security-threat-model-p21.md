# P21 安全威胁模型（Security Threat Model）

> **文档编号**：AF-THREAT-MODEL-P21@1
> **日期**：2026-11-06
> **机器投影**：`crash-atomicity.draft.json`（threat_matrix 16 行 × 10 属性）
> **纪律**：显式说明无法防御的攻击者能力；evidence_level 全部 MODEL_VERIFIED，无生产声称。

## 1. 威胁矩阵（P21-T01..T16，10 属性）

每行记录 threat_id、entry_surface、attacker_capability、precondition、
security_boundary、forbidden_behavior、mitigation、test_reference、
residual_risk、evidence_level。主题归类：

| 主题 | Threat ids | 主要缓解 |
|---|---|---|
| Release 旁路 | T01/T02 | 唯一 permit 源、legacy 入口删除、布尔 gate 降级诊断 |
| 提交后重绑定 | T03 | pre-commit commitment 进入 record digest（MGV-007） |
| Proof/permit 重用 | T04/T05 | 单次消费 registry、permit-id CAS（MGV-004/005） |
| Stale 权威/fence | T06/T07/T14 | revalidation、owner generation、takeover 重验（MGV-011） |
| 并发与 CAS | T08 | 单调 CAS version，单胜者 + conflict 计数 |
| 崩溃窗口 | T09/T10/T11/T12/T13 | C01-C18 分类，UNKNOWN 终结态，ACK 丢失非未启动 |
| 生产冒充 | T15 | production 构造器不可达（MGV-018） |
| 跨平面越权 | T16 | AUV/AHV/PBV/MGV 多层守卫保留 |

## 2. 攻击能力边界（任务 §17 强制声明）

模型**不能**防御：

1. **进程内任意代码执行**：攻击者可直接改写 `ActionTransitionStore`、`TestCommitAuthority`
   内存，私有字段与 CAS 只防误用不防内存级篡改；
2. **同时控制内部状态与可信引用**：本地 reference 与 chain 被同一攻击者重写时，
   内部哈希无法检测（继承 P19 `TRUST_BOUNDARY`）；
3. **跨进程/持久化攻击**：无 durable backend，无法证明线性化、持久 ACK 或跨库事务；
4. **真实外部 Provider**：外部效果 exactly-once、provider 幂等合同不在模型内；
5. **签名/锚点攻击**：无 KMS/HSM/External Anchor，密码学信任根缺失。

## 3. 残余风险与证据等级

全部 16 行 `evidence_level = MODEL_VERIFIED`；残余风险逐行记录于投影，
无一行声称生产安全合规。测试引用均指向真实测试函数（mandatory_gate、
precommit_binding、admission_atomicity、cross_plane、static_surface）。

## 4. 与历史威胁/故障矩阵关系

P18 F01-F18（审计平面）、P19 P19-F01..F16（硬化）、P20 P20-F01..F16（proof 绑定）
保持不变；P21-T01..T16 聚焦强制准入与原子性，id 空间独立、无碰撞。
