# P25 受限 Durable Prototype 准入合同（spec §10）

> **文档编号**：AF-DURABLE-PROTOTYPE-P25@1
> **日期**：2026-11-07
> **机器投影**：`durable-prototype-preflight.draft.json`
> **真实测试**：`tests/durable_prototype.rs`（5 测试）
> **纪律**：只形成技术合同与三档裁定，不实施、不连接任何持久后端。

## 1. 二十项最小持久状态

`minimum_durable_state_candidates()` 逐字段标注 `ModelOnly` 或
`BlockedMissingMachineContract` 与具体 blocker：durable store identity、
authority provenance、generation、fence、transaction identity、CAS、
action、intent、证据引用、authority revision、proof/permit 消费、
admission、start intent、audit reference/witness、outcome UNKNOWN、
reconciliation、recovery lineage、encoding version。

## 2. 十五条事务合同答复

`transaction_contract_answers()` 逐条回答 spec §10.2：同事务状态集合、
AuditStream 所有者、R-B 部分提交、revision/CAS 线性化、fence 验证点、
commit ACK 语义、ACK 丢失查询权威、ledger 丢失禁止重消费、repair 同事务、
provider 在事务外、UNKNOWN 对账、outbox 非 journal、draft commitment
只读、缺失 normative source、依赖/存储接口审批边界。

## 3. 受限候选（LOCAL_DURABLE_PROTOTYPE_ADMISSION_CANDIDATE）

12 项约束：本地文件系统测试后端（未实施）、无外部依赖、TEST_ONLY 临时
目录、测试进程内生命周期、离线单进程资源预算、rename 目录交换级原子提交、
显式 fsync 语义、revision 文件 + fence token、确定性崩溃点、同目录
crash/restart 实验、重放验证、teardown 清理，以及五项禁止生产用途。

## 4. 三档准入裁定

`evaluate_prototype_admission()` 返回
`PROTOTYPE_CONTRACT_PARTIAL`：合同材料完整但 durable machine sources 缺失，
因此 `PROTOTYPE_CONTRACT_READY_FOR_REVIEW` 与 `PROTOTYPE_BLOCKED` 均不触发；
`DURABLE_BACKEND_APPROVED`/`PRODUCTION_DURABILITY_VERIFIED` 在类型系统中
不可达，过度主张由 `reject_durable_overclaim` 返回 FTV-020。

## 5. 与 D-A 选型的关系

P23 的 `CONDITIONALLY_PREFERRED_D_A` 维持；P25 未发现要求降级为
`NO_ADMISSIBLE_CANDIDATE` 的失败证据，但新增的提交新鲜性与 repair 事务
证据只在内存模型成立。下一阶段若申请受限本地原型，须以本合同为输入
另行授权，P25 不自动批准实施。
