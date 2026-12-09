# P20 Proof Binding 兼容性影响与成熟度纪律（P20）

> **文档编号**：AF-PROOF-COMPAT-P20@1
> **日期**：2026-11-06
> **机器投影**：`approval-readiness.draft.json`、`cross-plane-proof.draft.json`
> **真实测试**：全工作区 1461 passed/0 failed、release probe、68-case 独立 oracle
> **纪律**：P20 为增量收紧；无 wire/ABI/domain 变化；P18/P19 投影字节保持、门禁继续校验。

## 1. 兼容性分析（八维）

| 维度 | P20 影响 |
|---|---|
| Existing Internal Behavior | P19 全部接口保留；新增 proof/witness/gate/recovery 模块，旧路径行为不变 |
| Public Reachable Behavior | 无公开 wire API；release 依赖方可新增使用 issuer/gate，但无法构造密封 proof/witness（probe 实测 E0616/E0603/E0596/E0308/E0599） |
| Test-only Behavior | 测试支持仍编译期隔离；新增 12 项探针逐条断言错误性质，环境性错误（E0432 等）显式拒收 |
| Digest Identity | 仍仅 `INTERNAL_AUDIT_SHA256_DRAFT`；14 个 HashV1 domain 零变化，无第 15 domain |
| Replay Semantics | 新增 proof 单次消费 registry 与重放诊断 PBV-003..007；Audit 仍不进 Reducer，UNKNOWN 仍禁止盲重试 |
| Wire Encoding | 无 AFIDL/ABI 编号；Journal Event 22、Command 11、Opcode 13、Decision 5 全冻结 |
| Historical Recovery | P18 八投影、P19 九投影字节不变；P20 八投影均带 `previous_draft` 溯源 P19 目录 |
| Future Compatibility Edge | 真实 Durable Backend、跨进程权威存储、crypto trust root、正式 TTL 语义均需独立授权与版本化兼容边 |

## 2. P19 → P20 API 迁移（内部消费者）

| P19 接口/做法 | P20 替代 | 消费者迁移 |
|---|---|---|
| `EvidenceAuthorityVerdict` 直接驱动动作 | `AuthorityProofIssuer::issue` → `ActionBoundAuthorityProof` + 启动前 `revalidate` | 先构造 `AuthorityProofContext`，由 snapshot 签发密封 proof |
| `DualGateVerdict` 布尔门禁（保留） | `ActionStartGate::admit(ActionStartRequest)` | 需要动作级诊断与零计数保证的调用方走新门禁 |
| recorder 内 `DurableWitness`（保留） | `TestCommitAuthority` + `AuditCommitWitness` | 经 `accept_append → commit_in_model → issue_test_witness` 获取绑定 witness |
| `place_hold/release_hold`（保留） | `issue_hold_operation` + `*_hold_authorized` | 结构化操作授权，绑定 hold_id/operation/revision |
| `append_correction`（`authorized:` 字符串，保留为格式辅助） | `issue_correction_authority` + `append_correction_authorized` | 结构化 stream/seq/evidence 绑定，跨 stream 拒绝 PBV-017 |
| `IncidentRecord::verify_cause`（保留） | `bind_incident_cause` + `verify_cause_bound` | incident 身份与 cause evidence 双重匹配 |
| `TrustedHeadReference::verify_stream` | 新增 `check_current`/`verify_stream_at` | 复用旧 reference 前先做版本生命周期检查 |

所有迁移在同一工作区内完成，无外部依赖方（crate 未发布）；P18/P19 测试零改动继续通过，
测试总数 1371 → 1461（净增 90：审计 crate +73、af-spec +16、doctest +3 等，按结果行计 170 → 178）。

## 3. 允许与禁止的成熟度声称（任务 §22.1）

允许且有实证：

- `AUTHORITY_PROOF_BINDING_MODEL_VERIFIED`（17 proof 测试 + 12 oracle A 组）；
- `AUDIT_COMMIT_WITNESS_MODEL_VERIFIED`（14 witness 测试 + 10 oracle B 组）；
- `ACTION_START_GATE_MODEL_VERIFIED`（13 gate 测试 + 12 oracle C 组）；
- `CRASH_RECOVERY_INVARIANT_VERIFIED`（C1-C16 + P20-F01..F16）；
- `RELEASE_PROOF_API_ISOLATION_VERIFIED`（12 项 release 探针逐条性质断言）。

禁止（投影显式列入 forbidden_claims，无构造路径）：
`PRODUCTION_DURABLE_COMMIT_VERIFIED`、`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED`、`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、
`PRODUCTION_SECURITY_CONFORMANCE_VERIFIED`、`RUNTIME_WIRE_FROZEN`。

## 4. 阻断保持与发布门

RATIFIED / FIELD_CLOSED / MACHINE_REGISTERED / CONFORMANCE_FROZEN 全 0；
`PRODUCTION_DURABLE_COMMIT_BLOCKED` 与 `DURABLE_AUDIT_NOT_VERIFIED` 并存；
P10 readiness 聚合仍为 RELEASE_BLOCKED；P17 alignment patch `applied=false`；
P18 `F01-F18`、P19 `P19-F01..F16` 矩阵零改动，P20 仅追加 `P20-F01..F16`。

## 5. 十门分级（任务 §20.2，实测状态）

1. Static Specification Gate：12 个 spec-check 子命令全部 EXIT=0；
2. Authority Proof Model Gate：proof 模块零模型错误；
3. Commit Witness Model Gate：五级状态与生产阻断生效；
4. Action Start Dual-proof Gate：全部拒绝路径零计数；
5. Crash Safety Gate：16 故障点确定性可复现；
6. Release API Isolation Gate：allowed 构建、denied 7 类错误性质齐全；
7. Independent Oracle Gate：68/68，Python stdlib 独立生成、再生 md5 一致；
8. Cargo Workspace Gate：fmt/clippy -D warnings/1461 测试全绿；
9. Guardian/cgroup Gate：未运行（无授权，保持阻断）；
10. Production Durable Gate：无构造路径，RELEASE_BLOCKED。
