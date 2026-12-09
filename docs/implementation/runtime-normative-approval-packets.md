# Normative Approval Packets — Runtime Decisions (P14)

> **文档编号**：AF-APPROVAL-PACKETS-P14@1
> **日期**：2026-11-05
> **性质**：可独立审查的规范裁定**请求包**，不是 RATIFIED 决议。机器投影：
> `docs/implementation/drafts/runtime-decision-review/approval-packets.draft.json`
> （schema `agentflow.internal.runtime-approval-packets/1-draft`，`ratified_packets=0`）。
> 依赖图投影：`approval-dependency.draft.json`。
> 每个 ND 恰好属于一个 packet；packet 的 REVIEWABLE 只表示七项审查条件满足，
> 批准权属于用户/规范权威，本仓库不存在写入 RATIFIED 的代码路径。

## 1. 审批包总览

| Packet | 决策 | 状态 | 所需授权 | 可否独立批准 |
|---|---|---|---|---|
| AP-01 Plan 编码批次 | ND-01, ND-02 | REVIEWABLE | AFIDL_NUMBERING | 可（与 Journal 无硬边） |
| AP-02 Journal schema 框架 | ND-03, ND-11 | REVIEWABLE | AFIDL_NUMBERING | 可（ND-11 硬依赖 ND-03，须同批或 ND-03 在先） |
| AP-03 身份与去重 | ND-06, ND-10 | BLOCKED_ON_DECISION | NORMATIVE_REVIEW + AFIDL_NUMBERING | 部分可：ND-06 可先裁，ND-10 须等待 |
| AP-04 正式 payload digest | ND-09 | BLOCKED_ON_DECISION | AFIDL_NUMBERING + 兼容边 | 否（硬等 ND-04） |
| AP-05 缺源延期批次 | ND-04, ND-05, ND-07, ND-08 | DEFERRED_MISSING_SOURCE | 来源补齐后 NORMATIVE_REVIEW | 否（仅记录解锁证据） |
| AP-06 NAMING-1 别名 | ND-12 | EXTERNAL_GATE_REQUIRED | NORMATIVE_RETRIEVAL 后 COMPATIBILITY | 否（外部 gate） |

## 2. AP-01 — Plan 编码批次（ND-01 / ND-02）

- **建议候选**：ND-01/C-B（正式 AFIDL record + ACE1 → HashV1）、ND-02/C-B（ACE1
  list-of-records，显式拒绝重复依赖）。
- **备选**：ND-01/C-A、ND-02/C-A（冻结现有 edition-tag 布局）。
- **来源证据**：v6 §24.1/§24.2、P3 `plan.rs`/`lockgraph.rs`、P13 ND-01/02。
- **测试证据**：`p12_*` 变异套件、`duplicate_edge_policies_are_observably_distinct`、
  `plan_candidates_differ_on_semantic_axes`。
- **关键发现（重复边三策略）**：同一条重复依赖在 reject / normalize / preserve 下产生
  三种可观察结果——拒绝无 digest、归一化后 2 条、保留为 3 条且字节不同（CE-02/DR-EDGE-01）。
  当前 LockGraph 排序但**不去重**，PlanCore 闭包则 `dedup_by` 归一化；两者语义不同，
  批准前不得修改 P3 代码迎合候选。
- **兼容性影响**：纯内部 draft 变化，无已发布 wire consumer、无真实持久化历史；正式化时
  需要 future compatibility edge，当前无生产迁移负担。
- **未决阻断**：AFIDL_NUMBERING 授权；重复边规范规则。
- **批准后果**：允许编号 plan/edge AFIDL 草案并计算 exact bytes；**不**自动 Golden Freeze。
- **驳回后果**：edition-tag 保持内部 draft，发布门继续阻断。
- **后续任务**：分配 field_no → exact bytes → 独立复核 → 另行申请 GOLDEN_FREEZE。

## 3. AP-02 — Journal schema 框架（ND-03 / ND-11）

- **建议候选**：ND-03/C-B（ExternalSemanticCandidate 与 CommittedJournalEventEnvelope
  双类型拆分，committed envelope 保留全部 15 字段）、ND-11/C-A（u32 fail-closed）。
- **备选**：ND-03/C-A（单一 15 字段 record）。
- **测试证据**：15 字段审计、AM-1..AM-8、`candidate_and_committed_authority_do_not_mix`、
  `unknown_draft_schema_version_is_rejected`、DR-VER-01。
- **未决阻断**：AFIDL_NUMBERING；版本作用域裁定（envelope / payload-type / family）。
- **批准后果**：允许两 record 与版本字段编号；内部 candidate struct 不自动成为 AFIDL。
- **后续任务**：编号 → 固化未知版本诊断映射 → 历史 journal 按解码版本绑定 replay。
- **依赖**：ND-11 → ND-03 为阻断边，禁止单独先批 ND-11。

## 4. AP-03 — 身份与去重（ND-06 / ND-10）

- **可先裁部分**：ND-06（结构化 key record）。**必须等待**：ND-10（硬依赖 ND-06）。
- ND-10 三候选全部保留：C-A 复用 `journal-event-payload` + 材料前缀；C-B 第 15 个专用
  domain；C-C 复合字段结构不增 domain。
- **domain 安全结论（机器投影 `dedupe_domain_analysis` 六问）**：
  1. 同 domain 复用存在类型混淆风险，隔离完全依赖尚无规范的材料边界；
  2. 前缀编码目前**无**无歧义语法——CE-06 证明朴素字符串拼接发生碰撞
     `(ab,c)` 与 `(a,bc)`，u64 BE 长度前缀的 tagged material 不碰撞；
  3. 14-domain 注册表未登记 dedupe 用途，复用属用途扩展，需正式裁定；
  4. 新 domain 是冻结表变更事件，需单独重授权；
  5. 两条路径都需要规范裁定，**不能仅因 domain 数量冻结就复用**。
- **测试证据**：DR-DEDUP-01..03、DR-CONF-01/02、DR-HASH-A/B、
  `naive_concat_prefix_admits_collision`、`prefix_separation_probe_produces_distinct_hashes`。

## 5. AP-04 — 正式 payload digest（ND-09）

- 唯一候选 ND-09/C-A：`HashV1(journal-event-payload, ACE1(payload))`。
- 硬阻断边 ND-09 → ND-04：payload schema/variant/requiredness/ordering 未规范前输出
  BLOCKED，不得回退复用 P5 内部裸 SHA-256 布局。
- 迁移已在 DIGEST_MIGRATION_INVENTORY 登记，禁止静默替换；Upcaster 依赖
  TODO-ARTIFACT-006。

## 6. AP-05 — 缺源延期批次（ND-04 / ND-05 / ND-07 / ND-08）

本 packet 不可批准，仅精确记录解锁条件：

| 决策 | 缺口 | 解锁条件 |
|---|---|---|
| ND-04 | TaskAttemptOutcome.failure 词汇、MigrationApplied epoch/rationale 字段、UNKNOWN 恢复规则、39+ wire 类型 | 补齐六类安全关键事件（TaskAttemptStarted/EffectReceiptRecorded/ChildStarted/TaskAttemptLost/EffectReconciliationResolved/MigrationApplied）的 producer authority、target identity、required fields、EventKey、candidate/accepted 边界、replay 依赖、UNKNOWN 恢复含义；禁止从 P4 fixture 反推正式字段 |
| ND-05 | EventId 派生 preimage、run/epoch 包含规则、takeover 规则 | ND-03 envelope shape 冻结后再审；内部 String 不自行升级 |
| ND-07 | logical_time 时钟源、赋值时刻、digest 参与 | 区分时间编码规则（v6 §24.1 微秒 primitive 已冻结）与业务语义（未冻结） |
| ND-08 | committed_at 语义边界权威来源 | 硬等 ND-07；建议候选（运营元数据、digest 排除）仅为 RECOMMENDED，状态保持 BLOCKED_MISSING_SOURCE |

## 7. AP-06 — NAMING-1（ND-12）

- 建议维持 ND-12/C-A：七条 prose mapping 仅作文档，`wire_alias_authorized=false`，
  22 个冻结机器名是唯一 wire 集合。
- 外部前置：NORMATIVE_RETRIEVAL 与 TODO-ARTIFACT-006 CompatibilityManifest；在此之前
  别名 variant 不得进入 wire（ADV-010 守卫）。

## 8. 审批依赖图（机器可读，见 `approval-dependency.draft.json`）

阻断边：`ND-11→ND-03`、`ND-09→ND-04`、`ND-05→ND-03`、`ND-06→ND-03`、
`ND-10→ND-06`、`ND-08→ND-07`。环检测（DFS 着色）为空；人工批准本身不被当作
机器依赖满足事件——外部 gate 单独列示（AFIDL_NUMBERING / GOLDEN_FREEZE /
NORMATIVE_RETRIEVAL / domain-registry-authorization / TODO-ARTIFACT-006）。

可拆分性六项结论：ND-01/02 联合批次推荐但可分；ND-03/11 联合或 ND-03 在先；
ND-09 必须等 ND-04；ND-10 必须等 ND-06；ND-08 必须等 ND-07；ND-12 外部 gate 优先。
