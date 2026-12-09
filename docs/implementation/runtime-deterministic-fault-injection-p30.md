# P30 确定性故障注入（runtime-deterministic-fault-injection）

> INTERNAL DRAFT / NON-NORMATIVE。

## 1. 注入纪律

只使用枚举注入（`TransactionFaultStage` 与 `#[cfg(test)]` 损坏钩子），
不使用 sleep、线程调度、进程杀死或随机数。每个注入点都是确定性的、可重复的。

## 2. 覆盖

- 每阶段错误：VALIDATE_REQUEST..PUBLISH_MODEL_STATE 的无突变断言（7 阶段矩阵）。
- RETURN_ACK：提交成立但 ACK 抑制，验证查询式恢复与幂等重投。
- 损坏模拟：`simulate_ledger_loss`、`simulate_stream_loss`、
  `simulate_index_loss`、`simulate_domain_removal`、`simulate_fact_removal`、
  `simulate_protected_index_removal`、`simulate_owner_takeover`、
  `simulate_volatile_loss`，全部 `cfg(test)`，release probe 证明外部不可达。
- 矩阵：32 故障行（17 字段）+ 20 威胁行（7 字段），id 顺序唯一，
  每行带测试与 oracle 引用，证据等级 MODEL_VERIFIED。

## 3. 范围声明

P30-T17（进程内任意代码执行）显式 undefended；真实 OS crash 依赖不在本阶段，
任何需要该证据的性质保持 BLOCKED。
