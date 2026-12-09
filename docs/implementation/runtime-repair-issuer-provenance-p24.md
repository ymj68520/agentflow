# P24 Repair Issuer Provenance（INV-P24-02）

> **文档编号**：AF-REPAIR-ISSUER-P24@1
> **日期**：2026-11-07
> **机器投影**：`repair-issuer-provenance.draft.json`
> **真实测试**：`tests/repair_issuer_provenance.rs`（12 测试）、
> `tests/repair_retention.rs`、`af-spec/tests/audit_evidence.rs`
> **纪律**：自供材料永远不是权威；执行前必须对当前快照重新解析。

## 1. P23 遗留缺口

P23 的 `RepairAuthorityIssuer::issue_proof(context)` 只校验
`RepairOperationContext::require_complete`。调用方自造 context 与匹配 digest
即可拿到密封 proof——格式良好不等于权威（spec §6.1）。P24 关闭该路径。

## 2. 四级签发阶段

| 阶段 | 机器 token | 达成条件 |
|---|---|---|
| 1 | `REFERENCE_WELL_FORMED` | context 字段完整（SAV-010 兜底） |
| 2 | `OBJECT_RESOLVED` | 快照中解析到真实权威对象 |
| 3 | `AUTHORITY_CONTEXT_VERIFIED` | digest/来源/run/epoch/scope 全部一致 |
| 4 | `REPAIR_OPERATION_AUTHORIZED` | 密封 `RepairAuthorityProof` |

唯一成功入口是 `issue_proof_resolved(context, snapshot, reference, resolution)`：
`SnapshotEvidenceResolver` 必须达到 authority-sufficient，随后再做操作级交叉校验
（AEV-003/SAV-012/SAV-013）。旧 `issue_proof` 恒定失败，detail 带 AEV-008。

## 3. 执行前重验（零追加保证）

`execute_repair_authorized` 新签名要求快照、证据引用、解析上下文与
`RepairProofUseRegistry`，并在任何 append 之前完成：

1. 目标 stream 身份（SAV-012）；
2. proof 单次使用登记（跨操作 SAV-011，同操作幂等）；
3. head 前置条件（变化即 AEV-011）；
4. 对**当前**快照重新解析——签发后的撤销/过期在此暴露（AEV-011）；
5. 证据 identity/digest 与 context 一致（SAV-012）；
6. authority revision 非零且快照 revision 匹配（SAV-013）。

全部失败路径断言 `stream.len()` 前后相等（new audit record count = 0）。

## 4. 负例矩阵覆盖

自供 context、对象缺失、对象撤销、digest/identity 不一致、来源不一致、
run/epoch/scope 不一致、revision 过期、跨 stream、跨操作 proof、head 变化、
签发后撤销、无证据 plan——均有确定性诊断且零追加。正常 backfill 保持
append-only 与幂等再执行。

## 5. 不变量保持

backfill 不签发 grant、不改 PolicyDecision、不驱动 reducer；
`STILL_UNKNOWN` 语义与 Legal Hold 隔离不受影响；AUV-013/AUV-014 闭包保持。
