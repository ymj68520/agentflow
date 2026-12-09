# P28 Durable 原型准入评审（INV-P28-05，规范 §8）

> INTERNAL DRAFT。源码：`durable_prototype.rs`。本阶段不实施任何真实持久化。

## 1. 复核范围（P27 六态标签保留）

20 个持久状态字段、15 个事务合同问答、12 项资源/隔离约束，共 47 行复核；标签：MODEL_VERIFIED / CONTRACT_DEFINED / MACHINE_SOURCE_MISSING / RESOURCE_APPROVAL_MISSING / ENVIRONMENT_EVIDENCE_MISSING / PRODUCTION_EVIDENCE_BLOCKED。

## 2. 环境条件（只读检查）

fwq 挂载 rw、518 GiB 可用、inode 空闲；P25 ext4 `emergency_ro` 永久保留为 `EmergencyRoObserved` 环境历史，当前可写不构成 crash/restart 可靠性证据。未执行崩溃、断电、fsync/rename 压力实验。

## 3. 准入裁定

`review_prototype_admission` 恒返回 `PROTOTYPE_CONTRACT_PARTIAL`：机器合同缺失、生产证据阻断、环境证据缺失任一存在即不能升级 READY_FOR_REVIEW。READY_FOR_REVIEW 也不等于批准实施。PAV-026（durable 合同冒充后端）、PAV-027（生产权威根请求）、PAV-028（跨进程权威）固定阻断。

## 4. 证据

`durable_prototype_admission.rs` 6 项（P27）、I 组 oracle 12 case、`durable-readiness.draft.json` 投影。下一阶段是否开展本地隔离持久化原型需独立授权。
