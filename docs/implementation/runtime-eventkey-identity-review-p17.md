# ND-06 EventKey 派生审查与幂等边界（P17）

> **文档编号**：AF-EVENTKEY-REVIEW-P17@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-lockgraph-preflight/eventkey-review.draft.json`
> **状态**：草案审查；ND-06 未正式裁定，ND-10 继续 OPEN，无 Semantic ID ABI 冻结。

## 1. 逻辑字段候选（继承 P16 修订，六字段）

`run_id`、`execution_epoch`、`logical_occurrence_binding`、`producer_identity`、
`semantic_uniqueness_slot`、`event_specific_correlation`。

六字段中哪些真正参与最终 EventKey **派生**仍待正式规范裁定；当前仅为候选清单，
参与/排除的逐项冻结不在本轮授权范围。

## 2. 物理与协调排除集（P17 扩展为七项）

P16 六项物理投递字段（`delivery_id`、`transport_attempt`、`dispatcher`、`region`、
`received_at`、`routing_metadata`）之外，P17 显式加入 **`owner_generation`**：
它属协调权威（v6 §24.18 RunOwnerGeneration），不是 EventKey 派生材料。
`verify_eventkey_review` 对七项中任一出现在逻辑材料中返回 LEV-014。

## 3. 九条幂等不变量（任务 §12.3，可执行）

| ID | 变化 | 预期 |
|---|---|---|
| IK-01 | 同逻辑候选重投递 | EVENT_KEY_STABLE |
| IK-02 | DeliveryId 变化 | EVENT_KEY_STABLE |
| IK-03 | Dispatcher 变化 | EVENT_KEY_STABLE |
| IK-04 | Region 变化 | EVENT_KEY_STABLE |
| IK-05 | Owner takeover（owner_generation 变化） | EVENT_KEY_STABLE |
| IK-06 | 同 Key + 同 dedupe 材料 | DUPLICATE |
| IK-07 | 同 Key + 不同 dedupe 材料 | CONFLICT（禁止 last-write-wins） |
| IK-08 | 不同 Key | event-specific semantic uniqueness 仍生效 |
| IK-09 | 以已提交 EventId 替代 EventKey | REJECTED_EVENT_ID_IS_NOT_EVENT_KEY |

独立 Python 语料 EK-01..07 与 Rust runner 双向对齐；篡改 expected/provenance/GOLDEN 标记均被拒绝。

## 4. 决策限制

- ND-06 硬依赖 ND-03 envelope 字段闭包（P16 SCV-012 守卫保留），ND-03 未正式闭包前不能 RATIFIED；
- ND-10 的 digest domain / tagged material 问题不受本轮修订影响，14 domain 表不变，保持 OPEN；
- 六字段候选不冻结为公开 Semantic ID ABI；EventKey 与 DedupeDigest 是两份不同合同，不合并；
- P15/P16 历史投影文件字节不动（本投影以 `p16_projection_modified: false` 留痕）。
