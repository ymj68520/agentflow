# P27 Durable 原型准入评审（INV-P27-05，规范 §12）

> INTERNAL DRAFT。源码：`durable_prototype.rs`。本阶段只准备审批输入，不实现后端。

## 1. 六态证据标签

`MODEL_VERIFIED`、`CONTRACT_DEFINED`、`MACHINE_SOURCE_MISSING`、`RESOURCE_APPROVAL_MISSING`、`ENVIRONMENT_EVIDENCE_MISSING`、`PRODUCTION_EVIDENCE_BLOCKED`。

## 2. 三类复核（共 47 行）

| 复核 | 行数 | 主要标签 |
|---|---|---|
| 20 个 durable 状态字段 | 20 | MODEL_VERIFIED / MACHINE_SOURCE_MISSING |
| 15 个事务合同问答 | 15 | CONTRACT_DEFINED / MACHINE_SOURCE_MISSING |
| 12 项资源/隔离约束 | 12 | MACHINE_SOURCE_MISSING / ENVIRONMENT_EVIDENCE_MISSING / PRODUCTION_EVIDENCE_BLOCKED |

## 3. 环境准入（默认值即 fwq 现状）

- mount：Writable；filesystem history：EmergencyRoObserved（P25 事件不解除）；
- 三项批准（专用分区、fsync/rename 实验、管理员审批）默认全 false；
- 历史故障或不可写 → `ENVIRONMENT_EVIDENCE_MISSING`；历史干净但无批准 → `RESOURCE_APPROVAL_MISSING`。

## 4. 裁定

`review_prototype_admission` 恒返回 `PrototypeContractPartial`：只要存在 MACHINE_SOURCE_MISSING / PRODUCTION_EVIDENCE_BLOCKED / ENVIRONMENT_EVIDENCE_MISSING 即不能升级到 READY_FOR_REVIEW。P25 的 `evaluate_prototype_admission` 保持原 PARTIAL 行为不变。`reject_prototype_overclaim(true)` 返回 TBV-027。

## 5. 未来受限原型的 14 项必要条件（规范 §12.3 追踪）

独立受控目录、显式资源上限、store authority owner、durable revision/CAS、durable fence、原子 proof/permit 消费、原子 admission/start intent、repair append/消费一致性、commit ACK 语义、crash/restart 恢复依据、durable checksum/版本、Provider UNKNOWN 阻断、非第二本 journal、生产数据隔离——全部未满足，保持阻断。

## 6. 证据

`durable_prototype_admission.rs` 6 项；I 组 oracle 12 case；`durable-prototype-admission.draft.json` 投影。
