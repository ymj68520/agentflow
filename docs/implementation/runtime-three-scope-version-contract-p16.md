# ND-11 三层版本契约与 Versioned Replay（P16）

> **文档编号**：AF-THREE-SCOPE-P16@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-contract-alignment/replay-safety.draft.json`
> **授权**：AUTH-DIRECTION-P16-02（THREE_SCOPES_SEPARATED，非 RATIFIED；wire 位置未冻结）

## 1. 三个分离作用域（任务 §7）

| 作用域 | 职责 | 独立升级 | 未知版本拒绝层 |
|---|---|---|---|
| SpecificationFamily | journal 规范族整体契约；约束允许的 envelope/payload 组合与 run/epoch baseline | 否 | run admission / journal open |
| Envelope | committed envelope 的 15 字段结构、requiredness、编码规则 | 否 | journal ingress，acceptance 之前 |
| PayloadType | 单种事件 payload 的 variant/field schema | **是** | 受影响事件的 payload decode |

三层在 `VersionBinding` 中是三个独立数值字段，`reject_merged_scopes`（ACV-008）禁止合并；
数值可以相同（如全为 1），语义字段不得合一。15 字段 envelope 不新增第 16 字段——版本信息优先
通过外层正式 Schema/Type Reference 表达；wire location 未决前保持独立候选元数据。
现有 `payload_schema_version` 继续只承载 PayloadType 版本，不兼编码另两层。

## 2. VersionBinding（内部候选，非 wire schema）

七字段：`family_version / envelope_schema_version / payload_type / payload_schema_version /
baseline_reference / compatibility_evidence / upcaster_reference_if_any`。全部为内部类型，
禁止注册为正式 wire schema；baseline 必须是显式钉扎引用，`mutable-latest` 标记被 ACV-010 拒绝。

## 3. 兼容性 Allowed(...) 检查（任务 §7.5）

由 P15 `VersionRegistryCandidate` 执行：未登记组合 → CONFLICT/UNSUPPORTED；未知 payload type →
MISSING_SCHEMA；未知 family/envelope → UNSUPPORTED_VERSION；无 latest 自动选择、无 draft token
推断、无 Worker/Region 最新配置解释历史；UPCAST_REQUIRED 仅在显式注册 upcaster 时可达。
独立 Python 语料 6 条 version case 与 Rust 全对齐（实验 C）。

## 4. R1-R10 Replay 决策表（任务 §8.2，全部可执行）

| 场景 | 判定 | 要点 |
|---|---|---|
| R1 全匹配 | REPLAY_PROCEED | 钉扎组合 KNOWN_SCHEMA |
| R2 未知 payload 版本 | HARD_FAIL | journal 事件硬失败 |
| R3 envelope 不兼容 | REJECT_CONFLICT | 已知版本但组合不允许 |
| R4 未知 family | REJECT_UNSUPPORTED_FAMILY | 拒绝打开不支持的规范历史 |
| R5 旧版本+已注册 upcaster | UPCAST_REQUIRED | 且 binding 必须携带 upcaster 引用 |
| R6 旧版本无 upcaster | HARD_FAIL | 禁止静默转换（ACV-011） |
| R7 未知 checkpoint | CHECKPOINT_REJECTED_FALLBACK | 拒缓存并从 canonical journal 重建 |
| R8 未知 journal payload | HARD_FAIL | cache miss 不能跳过未知事件 |
| R9 owner takeover | REPLAY_PROCEED | 所有权变化不改写历史 VersionBinding |
| R10 draft token | DRAFT_TOKEN_REJECTED | 0-draft/1-draft 不成为 @1（SCV-010 保留） |

R7/R8 的恢复差异由 `classify_recovery` 区分；P16 不实现正式 Upcaster Registry，
不修改 P4 Reducer 事件解释，内部通过的 replay 测试不宣称生产向后兼容。

## 5. 仍缺正式机器依据

三层的正式 wire location、family/envelope 兼容矩阵的注册值、upcaster 注册制品
（TODO-ARTIFACT-006）、与 ND-03 联合批准的编号前置。正式编号前所有版本行为保持候选性质。
