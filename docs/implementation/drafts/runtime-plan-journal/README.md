# Runtime Plan/Journal Machine-Contract Drafts (P11)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE**
> 日期：2026-11-05
> 机器 schema：`agentflow.internal.runtime-plan-journal-drafts/1-draft` 与
> `agentflow.internal.runtime-oracle-drafts/1-draft`（内部草案 schema，非 AFIDL 家族）

本目录存放 P11 的两个候选机器合同家族的**未注册草案**与独立 Oracle 草案：

| 文件 | 候选家族（提案 ID，非注册 SpecificationId） | 内容 |
|---|---|---|
| `plan-family.draft.json` | `agentflow.runtime.plan@1` | 9 个 Plan 家族草案合同（PlanCore/LockGraph/digest/semantics version/closure/obligation/inputs/publication） |
| `journal-family.draft.json` | 15 字段 envelope 审计、22 个事件 payload 草案、7 条 NAMING-1 别名 | `agentflow.runtime.journal@1` |
| `oracle-cases.draft.json` | 两个家族共用 | 21 个独立 Oracle case（STATIC×7 / NEGATIVE×8 / INVARIANT×4 / EXACT_DRAFT×2），无 GOLDEN_FROZEN |

## 纪律

1. 这些文件**不在** `spec/idl/` 下，规范性 AFIDL parser（要求已分配 field/case
   编号）不会编译它们；解析由 `af-spec::runtime_drafts` 的独立 Draft Parser 负责，
   违规产生稳定 `DCV-*` 错误码。
2. 唯一手工数据源是 `af-spec` 内的嵌入常量；本目录 JSON 由
   `spec-check runtime-drafts export {journal|plan|oracle}` 渲染，字节级一致性由
   测试 `committed_draft_bundles_match_embedded_exports` 强制。
3. 全部 76 个 journal 编号需求（15 envelope field_no + 22 variant case_no +
   39 payload field_no）与 9 个 plan 草案记录均为**待授权**，不构成已分配编号。
4. 内部 plain-SHA-256 与正式 HashV1 的迁移清单见 `DIGEST_MIGRATION_INVENTORY`；
   本阶段不改变任何 P5–P9 运行时行为。
5. JournalEventEnvelope 的 P11 审计结论：v6 §22.5 与 `af_durability` 结构均为
   **15 字段**且逐字段对应；P10 文档中的“14 字段”是文档缺陷，已纠正。

## P12 增补（2026-11-05）

新增两个字节级钉死的投影与对应人类文档：

| 文件 | schema | 内容 |
|---|---|---|
| `field-closure.draft.json` | `agentflow.internal.runtime-field-closure/1-draft` | 15 envelope + 4 plan 材料 + 22 事件闭包、2 Digest Material Manifest、AM-1..AM-8 权威矩阵；FIELD_CLOSED=0 |
| `registration-request.draft.json` | `agentflow.internal.runtime-registration-request/1-draft` | 76/9 编号需求重算、13 原语复用映射、前置工件；`registration_authorized=false`、`c4_staging_block_open=true` |

由 `spec-check field-closure export {closure|registration}` 渲染，
`committed_projections_match_embedded_data` 与 field-closure 子命令强制字节一致。
独立 Oracle 执行证据：`runtime_oracle` Runner 产出 60 verdict（38 冻结静态跨实现 +
20 结构 + 2 runtime-wire 不合格），详见 `../../phase-spec-p12-*.md`。
