# PlanCore / Envelope Schema Closure (P15)

> **文档编号**：AF-SCHEMA-CLOSURE-P15@1
> **日期**：2026-11-05
> **机器投影**：`docs/implementation/drafts/runtime-schema-closure/`（plan / envelope / packets 三份）
> **授权性质**：DESIGN_DIRECTION_AUTHORIZED（ND-01/C-B、ND-03/C-B、ND-11/C-A），非 RATIFIED。

## 1. 授权边界（AUTH-DIRECTION-01/02/03）

| 决策/候选 | 授权 | 允许 | 明确禁止 |
|---|---|---|---|
| ND-01/C-B | DIRECTION_AUTHORIZED | 细化 candidate record、字段/机器类型核对、inclusion/exclusion 验证、未注册 draft、原语子结构实验编码 | 分配 field_no、候选字节当冻结 canonical bytes、改 P3 digest、更新 PlanCoreDigest golden |
| ND-02/C-B | **ON_HOLD** | 三策略非规范模拟器、独立 expected、候选比较 | 修改 P3 `LockGraph::build`、宣布重复边政策闭合 |
| ND-03/C-B | DIRECTION_AUTHORIZED | 双类型字段约束、authority matrix、结构校验 | 把 P5 candidate struct 宣布为正式 AFIDL |
| ND-11/C-A | DIRECTION_AUTHORIZED（作用域未批准） | u32 原语、未知版本 fail-closed、作用域分析 | 合并三个版本作用域、自行选作用域 |

机器守卫：`check_direction_claim` 对未授权候选返回 SCV-001，对任何 ratified 声称返回 SCV-002；
`AUTHORIZED_DIRECTIONS` 每行都带 `scope_denied` 清单。

## 2. ND-01/C-B PlanCore Candidate Record

五个语义字段（14 属性合同见 `plan-candidate-schema.draft.json`）：

| field_path | 候选机器类型 | digest | 编码状态 |
|---|---|---|---|
| compiler_semantics_version | ACE1 string（SpecificationId 文本） | INCLUDED | 原语可实验编码 |
| canonical_record_version | ACE1 uint32，未知版本 fail-closed | INCLUDED | 原语可实验编码 |
| semantic_ir_closure | digest-ref record 有序列表（复合） | INCLUDED | NOT_EXECUTABLE_MISSING_SCHEMA |
| lock_graph_digest | digest-ref record（sha256/lock-graph/hex 复合） | INCLUDED | NOT_EXECUTABLE_MISSING_SCHEMA |
| component_pins | digest-ref record 有序列表（复合；允许空列表） | INCLUDED | NOT_EXECUTABLE_MISSING_SCHEMA |

排除边界（可执行，SCV-007）：SourceMap、BuildReport/CompileReport、CompilerDiagnostic、
presentation/UI、WorkerId、RegionId、CredentialLease、physical endpoint、operational/physical
capacity data 九类对象不得进入身份材料；测试逐类验证拒绝，同时验证五个合法字段不被误拒。

变异证据（实验 A，独立 Python expected）：base/mutant 两原语 record 的 ACE1 字节相异；
复合 digest-ref 字段以 `non-primitive/unknown shape token` 触发 EPV-003，保持
NOT_EXECUTABLE_MISSING_SCHEMA，无临时编号、无占位字节。

## 3. ND-03/C-B Candidate / Committed 双类型

- **ExternalSemanticCandidate** 可携带：event_key、run_id、execution_epoch、event_type、
  source、target、causation、payload（与 P5 `ExternalSemanticCandidate` 现有字段一致）。
- **禁止携带（6 项）**：event_id、journal_seq、logical_time、committed_at（P11 四 assigned 字段）
  加 journal_writer_fence、payload_digest——伪造任一项返回 SCV-007。
- Committed Envelope 保留全部 15 字段（与 P11 `ENVELOPE_FIELD_DRAFTS` 逐名对齐，零删除零合并）；
  缺字段 SCV-015、digest 不匹配 SCV-016、未知 durable field/event variant SCV-017。
- 权威四列（candidate_may_declare / ingress_validates / acceptance_rechecks / writer_assigns）
  在 `envelope-dual-type.draft.json` 逐字段机器化；10 个双向负例（ENV-NEG-01..10）带稳定码，
  由独立 Python 语料与 Rust runner 双向执行。
- Run/Epoch 绑定由 `validate_run_epoch_binding` 对 store 当前 owner 状态校验（错误 epoch → SCV-017）。
- 结构排除不等于真实 Ingress 安全：报告不把 P5 内部 struct 的字段缺席当作 Ingress 验证完成，
  真实 ingress 路径仍属 P5 gate/fencing 测试范围。

## 4. ND-06 前置 EventKey 审查

六字段候选（run_id、execution_epoch、logical_occurrence_binding、producer_identity、
semantic_uniqueness_slot、delivery_id）；delivery_id 与 EventKey 显式分离；owner takeover
不变性由 `event_key_stable_under_takeover` 执行；ND-03 字段闭包未完成前
`nd06_formal_completion_allowed()` 恒 false（SCV-012 守卫），ND-10 domain 不做任何决定。

## 5. 成熟度与门禁

`spec-check schema-closure` 实测：SCV 错误 0、oracle 53/53 通过、五投影字节同步、
P10 聚合 RELEASE_BLOCKED、MACHINE_REGISTERED=0、FIELD_CLOSED=0、ratified=0。
三项方向授权不改变任何正式机器成熟度。
