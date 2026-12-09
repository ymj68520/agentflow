# P25 故障与威胁模型（spec §18）

> **文档编号**：AF-SECURITY-THREAT-P25@1
> **日期**：2026-11-07
> **机器投影**：`authority-freshness.draft.json`、矩阵函数
> `p25_fault_matrix()`/`p25_threat_matrix()`
> **纪律**：18 故障 / 16 威胁，全部确定性注入，无 sleep、无随机调度。

## 1. 故障矩阵 P25-F01..F18（12 属性）

每行包含 fault_id、precondition、authority_state、transaction_state、
fault_point、committed_facts、unknown_facts、forbidden_transition、
expected_diagnostic（FTV 码）、recovery_requirement、test_reference、
oracle_reference。分组：

- 权威新鲜性 F01–F05（FTV-001..005）；
- CAS/intent/token F06–F08（FTV-006..008）；
- Repair 一致性 F09–F15（FTV-009..015）；
- 生产器/成熟度 F16–F18（FTV-016/017/020）。

validator 断言所有故障行诊断均以 `FTV-` 开头，矩阵维度 18。

## 2. 威胁矩阵 P25-T01..T16

攻击面：提交门重放、generation/fence/ledger 新鲜性、policy 撤销、
intent 冲突、repair 半事务、repair ACK、stale head、commitment 生产器、
legacy key、oracle backfit、模型重启、D-B 部分提交、D-C outbox，以及
T16 进程内任意代码执行。

## 3. 不可防御残余风险

1. 进程内任意代码执行（T16）：密封类型提高门槛但非信任根；
2. 跨进程权威/线性化：无信任根与 durable owner store；
3. Provider exactly-once：idempotency 合同缺失时外部效果不可消除；
4. 易失恢复：无 durable backend 时进程销毁即事实丢失；
5. R-B 独立所有者：部分提交只能检测与对账，不能原子化。

全部行 `evidence_level = MODEL_VERIFIED`，无生产线性化或分布式单次使用
声明。历史 P18–P24 矩阵不重编号、不改写。
