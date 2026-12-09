# Candidate-by-Candidate Compatibility Proof (P14)

> **文档编号**：AF-COMPAT-PROOF-P14@1
> **日期**：2026-11-05
> **机器投影**：`docs/implementation/drafts/runtime-decision-review/approval-packets.draft.json`
> 的 `compatibility_assessments`（22 条，每候选一条）与 `consumer_facts`。
> **状态**：全部候选为未注册 draft；无 RATIFIED、无正式 ABI 分配、无 Golden 变更。

## 1. 七分类词汇与消费者事实

每个候选按七类变化独立标注（不把内部模型差异统一记为生产 Upcaster）：

1. Internal Draft Artifact Change
2. Formal Wire Encoding Change
3. Semantic Identity Change
4. Replay Semantics Change
5. Historical Recovery Change
6. Published ABI Change
7. Golden/Corpus Change

消费者事实（对全部候选成立）：

- Plan/Journal 机器 shape **不存在已发布 wire consumer**；
- P5 **无真实 durable backend**，不存在真实持久化历史；
- 当前差异只影响内部夹具与 draft 制品；
- 冻结的 ACE1/HashV1/digest conformance corpus 任何情况下不得覆盖。

因此所有 22 条评估中第 2/5/6/7 类均为 **false**；Upcaster 需求只允许取
`NOT_REQUIRED` 或 `FUTURE_COMPATIBILITY_EDGE`，由 ADV-011 守卫防止夸大。

## 2. 分候选结论（摘要）

| 候选 | 内部 draft | 语义身份 | Replay | Upcaster | 关键说明 |
|---|---|---|---|---|---|
| ND-01/C-A | 是 | 否 | 否 | NOT_REQUIRED | 追认未审查布局，无未知字段拒绝规则 |
| ND-01/C-B | 是 | 是 | 是 | FUTURE_EDGE | 正式化时字节改变，迁移负担自 consumer 存在时起算 |
| ND-02/C-A | 是 | 否 | 否 | NOT_REQUIRED | 冻结“保留重复边”的观察语义 |
| ND-02/C-B | 是 | 是 | 是 | FUTURE_EDGE | 拒绝重复边改变可观察结果，P3 批准前不动 |
| ND-03/C-A | 是 | 否 | 是 | FUTURE_EDGE | 内部 struct 已与 15 字段同构 |
| ND-03/C-B | 是 | 是 | 是 | FUTURE_EDGE | 双类型边界，candidate struct 不自动成为 AFIDL |
| ND-04/C-A | 是 | 是 | 是 | FUTURE_EDGE | 最大编号批次，failure 词汇缺口阻断冻结 |
| ND-05/C-A | 是 | 是 | 是 | FUTURE_EDGE | 内容寻址 id 迁移仅在 consumer 出现时发生 |
| ND-05/C-B | 是 | 否 | 否 | NOT_REQUIRED | 与现有内部 String 一致，命名空间规则仍缺 |
| ND-06/C-A | 是 | 是 | 是 | FUTURE_EDGE | P5 DedupeInput 正式化迁移，已在迁移清单 |
| ND-06/C-B | 是 | 是 | 是 | FUTURE_EDGE | 新 domain 本身是独立规范事件 |
| ND-07/C-A | 是 | 否 | 否 | NOT_REQUIRED | 编码规则存在，时钟语义未选 |
| ND-07/C-B | 是 | 否 | 否 | NOT_REQUIRED | counter 作用域/takeover 规则未决 |
| ND-08/C-A | 是 | 否 | 否 | NOT_REQUIRED | 显式 digest 排除，字段按 v6 保留 |
| ND-08/C-B | 是 | 是 | 是 | FUTURE_EDGE | 时间耦合身份，无来源支持，仅候选 |
| ND-09/C-A | 是 | 是 | 是 | FUTURE_EDGE | ND-04 后版本化迁移，禁止静默替换 |
| ND-10/C-A | 是 | 是 | 是 | FUTURE_EDGE | 前缀语法必须规范，朴素拼接被 CE-06 否决 |
| ND-10/C-B | 是 | 是 | 是 | FUTURE_EDGE | 第 15 domain 需授权的注册表/corpus 扩展 |
| ND-10/C-C | 是 | 是 | 是 | FUTURE_EDGE | 与 ND-06 key record 批次耦合，不增 domain |
| ND-11/C-A | 是 | 否 | 是 | FUTURE_EDGE | fail-closed 内部已存在，作用域裁定未决 |
| ND-12/C-A | 否 | 否 | 否 | NOT_REQUIRED | 纯维持冻结现状 |
| ND-12/C-B | 是 | 否 | 是 | FUTURE_EDGE | 仅在 CompatibilityManifest 存在后可构造 |

## 3. Upcaster 触发纪律

- 现在**没有**任何候选被标记为已部署的必需迁移：无 wire consumer、无持久化历史，
  声称当下生产 Upcaster 负担即触发 ADV-011。
- 以下对象在正式化时**将**需要版本化 Upcaster（未来义务，非当前负担）：ND-09/C-A
  （internal SHA-256 → HashV1，已在 12 行 DIGEST_MIGRATION_INVENTORY）、ND-06/C-A
  （DedupeInput 迁移）、所有 ACE1 重编码候选（ND-01/C-B、ND-02/C-B、ND-03 两候选）。
- TODO-ARTIFACT-006（Upcaster/CompatibilityManifest）关闭前，任何“静默替换”路径都被
  `internal_digest_skipping_migration_is_rejected` 等既有测试阻断。

## 4. 不得覆盖的冻结制品

- `spec/conformance/digest/**` HashV1 独立 corpus；
- ACE1 grammar 与既有 frozen corpus；
- 14 个 digest domain、74 SpecificationId、531 规则、775 ABI、17 AFIDL 模块；
- portable-root-export golden、P2 runtime golden（draft_blocked）、Analysis8 staging。

P14 对上述路径修改数为 **0**；所有新字节仅存在于 `docs/implementation/drafts/**`。
