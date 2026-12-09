# Normative Decisions Required — Runtime Canonical Material (P13)

> **文档编号**：AF-NORMATIVE-DECISIONS-P13@1
> **日期**：2026-11-05
> **性质**：规范裁定**请求材料**，不是 RATIFIED 决议。机器投影：
> `docs/implementation/drafts/runtime-canonical-material/normative-decisions.draft.json`
> （schema `agentflow.internal.runtime-normative-decisions/1-draft`，`ratified_decisions=0`）。
> 多候选问题保留全部候选，不自行消除选择；建议方案不构成批准。

## 决策清单（ND-01..ND-12）

每项的完整字段（冻结约束/候选语义差异/字节影响/兼容影响/关联测试）以机器投影为准，本文给出裁定要点。

| ID | 议题 | 当前状态 | 主要候选 | 建议（非 RATIFIED） | 所需授权 |
|---|---|---|---|---|---|
| ND-01 | PlanCore Payload Schema | APPROVAL_REQUIRED | 冻结现有 edition-tag 布局 vs ACE1 record+field_no | ACE1 record，不追认 ad-hoc edition tag | AFIDL_NUMBERING |
| ND-02 | LockGraph Payload Schema | APPROVAL_REQUIRED | 冻结 digest 三元组 vs ACE1 list-of-records | list-of-records，并显式规定重复依赖拒绝 | AFIDL_NUMBERING |
| ND-03 | Journal Envelope Canonical Shape（15 字段） | APPROVAL_REQUIRED | 单一 15 字段 record vs candidate/envelope 双类型拆分 | 双类型拆分，committed envelope 保留 15 字段 | AFIDL_NUMBERING |
| ND-04 | 22 Event Payload Shape | BLOCKED_MISSING_SOURCE | 22 ACE1 variant（39+ 字段编号） | 先补齐 failure 词汇与 MigrationApplied 字段 | AFIDL_NUMBERING + GOLDEN_FREEZE |
| ND-05 | JournalEventId | BLOCKED_MISSING_SOURCE | 内容寻址 HashV1 vs 接受期不透明 id | 待 envelope shape 冻结后再定，内部 String 不升级 | NORMATIVE_REVIEW |
| ND-06 | JournalEventKey | APPROVAL_REQUIRED | 结构化 key record vs 新增 dedupe domain | 优先结构化 record + 复用既有 domain 加材料前缀 | AFIDL_NUMBERING |
| ND-07 | logical_time | BLOCKED_MISSING_SOURCE | timestamp 微秒 vs 单调逻辑计数器 | 证据不足，保持 UNSPECIFIED | NORMATIVE_REVIEW |
| ND-08 | committed_at | BLOCKED_MISSING_SOURCE | 运营元数据（digest 排除）vs 语义提交序字段 | 倾向前者，待 ND-07 联动裁定 | NORMATIVE_REVIEW |
| ND-09 | payload_digest 正式化 | APPROVAL_REQUIRED | HashV1 over ACE1 canonical payload（唯一候选） | ND-04 后执行，版本化迁移禁止静默替换 | AFIDL_NUMBERING + 兼容边 |
| ND-10 | dedupe_digest | OPEN | 复用 journal-event-payload + 材料前缀 vs 新专用 domain | 复用 domain，避免第 15 个 domain | NORMATIVE_REVIEW + AFIDL_NUMBERING |
| ND-11 | Payload Schema Version | READY_FOR_NORMATIVE_REVIEW | u32 fail-closed（唯一候选） | 明确 /1-draft 不会静默成为 wire 版本 | AFIDL_NUMBERING |
| ND-12 | NAMING-1 Wire Alias | APPROVAL_REQUIRED | 永久仅映射 vs 未来 CompatibilityManifest alias | 维持仅映射；alias 只经未来兼容清单 | NORMATIVE_RETRIEVAL 后兼容批准 |

## 依赖图与“无 Golden 不编号”循环的解除（任务 §9）

十阶段安全顺序（机器投影 `dependency_dag`，NDV-005 环检测）：

1. field-semantics-confirm → 2. candidate-schema-confirm → 3. independent-structural-expected
→ 4. numbering-authorize → 5. formal-afidl-abi-numbering → 6. exact-bytes-on-final-schema
→ 7. independent-expected-recheck → 8. golden-freeze → 9. registry/staging/portable（C-4 批次）
→ 10. specification-release。

关键论证：循环只在“编号要求 Frozen Bytes、而 Frozen Bytes 又要求编号”同时成立时出现。
阶段 3 的**结构性**独立 expected 不依赖编号即存在（P12/P13 已实证），阶段 6 的 exact bytes
在阶段 5 编号完成后产生，因此不存在反向边；测试 `golden_numbering_paradox_is_resolved_by_stage_ordering`
机器化该顺序。

## 状态词汇（内部审查态，非规范注册态）

`OPEN` / `READY_FOR_NORMATIVE_REVIEW` / `BLOCKED_MISSING_SOURCE` / `APPROVAL_REQUIRED`。
NDV-001..006 保证：无重复 ID、无缺源、无未授权 RATIFIED、无空影响分析、DAG 无环、gate 非空。
