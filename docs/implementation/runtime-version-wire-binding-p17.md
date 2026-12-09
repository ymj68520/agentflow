# ND-11 三层版本候选 Wire Binding（P17）

> **文档编号**：AF-VERSION-WIRE-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/version-wire-binding.draft.json`
> **授权**：ND-11/C-A 与 THREE_SCOPES_SEPARATED 仍仅为 DESIGN_DIRECTION_AUTHORIZED；全部候选
> `WIRE_LOCATION_UNDECIDED`，不进入 `spec/idl/**`。

## 1. 三个候选（任务 §8.2，各 13 项机器约束）

| 候选 | Family 来源 | Envelope 来源 | Payload 来源 | 主要阻断 |
|---|---|---|---|---|
| **V-A** Pinned Baseline + Schema Reference | Run/Epoch Baseline | 外层 Schema/Type Reference | 现有 `payload_schema_version`（字段 7） | RunManifest/EpochManifest AFIDL 缺失 |
| **V-B** Durable Record Context | 与 Journal Record 同事务持久化的版本上下文（信封外） | 同左 | 同上 | Production Durable Backend 不存在；上下文不得成为第二 truth |
| **V-C** Versioned Type Identity | 钉扎规范族引用 | TypeSchemaDigest 等内容身份 | 仍单独表达 | Type schema 归档契约与 envelope 引用 AFIDL |

三者均为非规范候选；未知版本 fail-closed，缺失上下文拒绝（无 ambient latest 补全）。

## 2. 第十六字段禁令（任务 §8.3/§11.1）

- JournalEventEnvelope 冻结为 **15 字段**（`ENVELOPE_FIELD_MATRIX.len() == 15` 可执行断言）；
- `family_version`、`envelope_schema_version` 作为信封字段被 LEV-007 拒绝
  （`reject_sixteenth_envelope_field`，含字段计数漂移检测）；
- 外层版本上下文只允许属于：Run/Epoch Manifest、Type Schema Reference、Durable Storage Record Context
  或其他规范认可的封装层；无正式依据前保持 WIRE_LOCATION_UNDECIDED；
- 现有 `payload_schema_version` 继续只承载 PayloadType 版本，不兼编码另两层（WL-08 语料锁定）。

## 3. 三层独立性保持

Family/Envelope/PayloadType 在内部 `EpochVersionBinding` 中是三个独立数值字段；数值可相同（如全为 1），
语义字段不得合一（继承 P16 ACV-008 纪律，P17 由 LEV-008 词汇延续）。兼容矩阵仍由钉扎注册表候选执行，
无 latest 自动选择、无 draft token 推断、无 Worker/Region 配置解释历史。

## 4. 仍缺正式机器依据

三层正式 wire location、family/envelope 兼容矩阵注册值、upcaster 注册制品（TODO-ARTIFACT-006）、
与 ND-03 联合批准的编号前置。正式编号前所有版本行为保持候选性质，AFIDL_NUMBERING 前置不满足。
