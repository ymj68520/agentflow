# P23 Durable Prototype 准入合同

> **文档编号**：AF-PROTOTYPE-ADMISSION-P23@1
> **日期**：2026-11-07
> **机器投影**：`approval-readiness.draft.json`
> **真实测试**：`tests/durable_decision.rs::prototype_contract_*`
> **纪律**：只允许 MODEL_VERIFIED / DURABLE_CONTRACT_CANDIDATE / BLOCKED 四级。

## 1. 15 字段最小合同

`prototype_admission_contract()` 列出 state authority owner、store identity provenance、
owner generation fence、CAS revision、proof consumption、admission state、
protected action identity、exact intent commitment、audit commit reference、
commit witness requirement、action start state、outcome/UNKNOWN、
reconciliation reference（**BLOCKED_MISSING_MACHINE_CONTRACT**）、
recovery lineage（DURABLE_CONTRACT_CANDIDATE）、version compatibility。

## 2. 十四问结论（任务 §13.2 摘要）

同事务提交：proof consumption + admission + action start；
最终一致：外部 effect、outcome 观察；立即阻断：stale writer、foreign store、非规范 commitment；
durable commit 证明：当前缺失真实持久 ACK；ACK 丢失查询权威 store：待 durable owner 合同；
admission 与 invocation 已在四平面事实中类型分离；外部效果必须有 provider idempotency；
UNKNOWN 必须 reconciliation；避免第二份 journal：outbox 明确非 canonical；
缺 Normative Source 字段已逐字段标注；安全/资源门禁授权仍 BLOCKED。

## 3. 状态分级

无任何字段达到 `PRODUCTION_DURABLE_VERIFIED`；下一阶段受限原型申请需先解决
reconciliation reference 与 recovery lineage 的机器合同。
