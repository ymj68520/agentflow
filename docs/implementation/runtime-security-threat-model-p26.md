# P26 安全威胁模型（P26-T01..T16 / F01..F24）

> **文档编号**：AF-SECURITY-THREAT-P26@1
> **日期**：2026-11-09
> **机器投影**：`security-threats.draft.json`；矩阵函数 `p26_fault_matrix()` / `p26_threat_matrix()`
> **纪律**：全部确定性注入，无 sleep、随机调度、真实网络或 Provider。

## 1. 故障矩阵维度

24 个故障（P26-F01..F24）每行携带 preconditions、authority_state、
mutation_boundary、forbidden_transition、expected_diagnostic（全部 ECV 码）、
recovery_requirement、test_reference、oracle_reference。分组：

- F01–F06 强制新鲜性（ECV-001..006）；
- F07–F10 Grant/Policy 来源与撤销（ECV-007..010）；
- F11–F15 Repair 路径闭包与恢复（ECV-011..015）；
- F16–F19 Canonical Commitment（ECV-016..019）；
- F20–F22 恢复事实（ECV-020..022）；
- F23–F24 成熟度与发布（ECV-023/024）。

validator 断言所有故障诊断均以 `ECV-` 开头且矩阵维度固定为 24。

## 2. 威胁矩阵与残余风险

16 个威胁（P26-T01..T16）覆盖：类型级 freshness 绕过、revision/fence/CAS 篡改、
grant 撤销/无源、扁平 repair 半事务、proof 双消费、ACK 重放、非法 commitment、
witness 旁路、legacy key、oracle backfit、模型重启、UNKNOWN 盲重试、D-B 部分提交，
以及 T16 进程内任意代码执行。

不可防御残余风险（显式记录，不伪装为已覆盖）：

1. 任意进程内代码执行（T16）：密封类型提高门槛但非信任根；
2. 跨进程权威/线性化：无信任根与 durable owner store；
3. Provider exactly-once：idempotency 合同缺失；
4. 易失恢复：无 durable backend 时进程销毁即事实丢失；
5. R-B 独立所有者：部分提交只能检测与对账，不能原子化。

全部威胁行 `evidence_level = MODEL_VERIFIED`，无生产线性化或分布式单次使用声明。
P18–P25 矩阵不重编号、不改写。
