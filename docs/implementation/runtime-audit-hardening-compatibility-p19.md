# P19 硬化兼容性影响与成熟度纪律（P19）

> **文档编号**：AF-HARDENING-COMPAT-P19@1
> **日期**：2026-11-06
> **机器投影**：`approval-readiness.draft.json`、`api-surface.draft.json`
> **真实测试**：全工作区回归、release 探针、36-case 独立 oracle
> **纪律**：内部 API 收紧属于授权范围；无 wire/ABI/domain 变化；P18 历史投影保持可追踪。

## 1. 兼容性分析（八维）

| 维度 | P19 影响 |
|---|---|
| Existing Internal Behavior | 危险可变 API 移除/降级为 `#[cfg(test)]`；公共 append/verify 语义不变 |
| Public Reachable Behavior | 无公开 wire API；release 依赖方仅能使用不可变历史与纯验证器（allowed 探针证明） |
| Test-only Behavior | 故障注入从“公开但 doc(hidden)”改为编译期 test-gated；策略 B 纯验证器接管外部篡改测试 |
| Digest Identity | 仍仅 `INTERNAL_AUDIT_SHA256_DRAFT`；14 个 HashV1 domain 零变化，无第 15 domain（AUV-007 守卫） |
| Replay Semantics | Audit 仍不进入 Reducer；动作机 UNKNOWN 重试阻断是新增内部安全状态，不改既有 replay 路径 |
| Wire Encoding | 无 AFIDL/ABI 编号；Journal Event 22、Command 11、Opcode 13、Decision 5 全冻结 |
| Historical Recovery | P18 八投影字节不变、audit-evidence 门禁继续校验；P19 投影以 `previous_draft` 字段溯源 |
| Future Compatibility Edge | 真实 Durable Backend、crypto trusted head、外部 anchor 均需独立授权与版本化兼容边 |

## 2. P18 → P19 API 迁移（内部消费者）

| P18 接口 | P19 替代 | 消费者迁移 |
|---|---|---|
| `fault_injection::*`（pub） | `#[cfg(test)] mod fault_injection`（crate 内）+ `AuditStream::verify_record_material` | 外部测试改为构造损坏副本走纯验证器 |
| `records_mut_for_fault_injection` | `#[cfg(test)] records_mut_internal` | 仅 crate 内单测可达 |
| `with_test_anchor(&str)` | `with_test_reference(&TrustedHeadReference)` | segment 测试改用完整参考对象 |
| `place_hold(id, &str)` | `place_hold(id, &credential, &resolver, category)` | 引入 resolver 注册 credential |
| `execute_repair(s, h, req)` | `execute_repair(s, h, req, &authority_verdict)` | 调用方先过 Primary Evidence Resolver |

所有迁移在同一工作区内完成，无外部依赖方（crate 未发布）；P18 测试经改造后总数增加（65→83 集成测试 + 3 doctest）。

## 3. 允许与禁止的成熟度声称（任务 §23 最终纪律）

允许且有实证：

- `AUDIT_API_ISOLATION_VERIFIED`（编译失败探针 + compile_fail doctest）；
- `PRIMARY_EVIDENCE_RESOLUTION_MODEL_VERIFIED`（resolver 9 测试）；
- `ACTION_CRASH_SAFETY_MODEL_VERIFIED`（动作机 6 测试 + F01-F16）；
- `TEST_REFERENCE_HEAD_VERIFIED`（trusted head 6 测试）；
- `AUDIT_AUTHORITY_BOUNDARY_TESTED`（hold/repair/incident 权威边界）。

禁止（投影显式列入 forbidden_claims，无构造路径）：
`PRODUCTION_AUTHORITY_VERIFIED`、`EXTERNAL_EXACTLY_ONCE_VERIFIED`、`REAL_DURABLE_AUDIT_VERIFIED`、
`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、`PRODUCTION_AUDIT_COMPLIANCE_VERIFIED`、`RUNTIME_WIRE_FROZEN`。

## 4. 阻断保持与发布门

RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；`DURABLE_AUDIT_NOT_VERIFIED` 是唯一 durable 状态；
RELEASE_READINESS=RELEASE_BLOCKED。P17 `PATCH_PARTIAL`、`WIRE_LOCATION_UNDECIDED`、CC17-05、Edge Identity 三缺源、
`ISOLATED_DIGEST_CAUSALITY_UNVERIFIED` 均未被关闭（oracle XPL-06 与 af-spec 测试持续断言）。
775 ABI、74 SpecificationId、531 规则、P3 publishable 三 blocker 全部保持。
