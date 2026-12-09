# P24 事务安全威胁与故障矩阵（spec §20）

> **文档编号**：AF-TRANSACTION-THREATS-P24@1
> **日期**：2026-11-07
> **机器投影**：`transaction-model.draft.json`、`crash-recovery.draft.json`
> **真实测试**：`p24_fault_matrix()`/`p24_threat_matrix()` 维度断言
> **纪律**：每个故障映射到稳定诊断与测试/oracle 引用；模型边界外的能力
> 明确标注为不可防御。

## 1. 故障矩阵（P24-F01..F16，12 属性）

每个 `P24FaultRow` 携带：fault_id、precondition、state_owner、
authority_source、fault_point、committed_facts、unknown_facts、
forbidden_transition、expected_diagnostic、recovery_requirement、
test_reference、oracle_reference。覆盖：

| 组 | Fault | 诊断 |
|---|---|---|
| Store 权威 | F01 未注册、F02 伪造标签、F03 handoff、F04 外 ledger | AEV-001/002/004/005 |
| Repair | F05 自签发、F06 撤销对象、F07 proof 二次使用 | AEV-008/009、SAV-011 |
| Commitment | F08 冒号解析分歧 | AEV-012 |
| Oracle | F09 backfit | AEV-016 |
| 事务 | F10 CAS、F11 ACK 丢失、F12 takeover、F13 易失丢失 | AEV-017/019/006/020 |
| D-B/D-C | F14 部分提交、F15 无 idempotency、F16 durable 冒称 | AEV-022/023/024 |

## 2. 威胁矩阵（P24-T01..T16）

攻击面覆盖：门禁标签冒认、同 digest 共享、generation handoff、外 ledger、
fence、TEST_ONLY 提升、repair 自签发、未解析证据、proof 复用、parser 分歧、
oracle backfit、CAS 双写、ACK 丢失、易失重启、split/outbox 冒称，以及
T16——进程内任意代码执行。

## 3. 不可防御的残余风险（诚实声明）

1. **进程内任意代码执行**：攻击者控制内存与引用时，密封类型只能提高门槛，
   不构成信任根；该项显式列为模型边界外。
2. **跨进程状态篡改**：没有跨进程信任根与 durable owner store，
   `PRODUCTION_STORE_AUTHORITY_BLOCKED` 无构造路径。
3. **外部 exactly-once**：provider idempotency 合同缺失时，外部效果不确定性
   无法在内存模型内消除（AEV-023）。
4. **易失恢复**：durable backend 不存在时，进程销毁即事实丢失，
   `VOLATILE_STATE_LOST` 是唯一诚实输出。

## 4. 证据级别

所有行 `evidence_level = MODEL_VERIFIED`；不出现生产级线性化、分布式单次
使用或外部 exactly-once 声明。矩阵维度由
`af-spec/tests/authority_enforcement_transaction.rs::governance_blockers_are_preserved`
固定为 16/16。
