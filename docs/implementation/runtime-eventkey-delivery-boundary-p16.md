# ND-06 EventKey / DeliveryId 严格分离（P16 修订）

> **文档编号**：AF-EVENTKEY-BOUNDARY-P16@1
> **日期**：2026-11-06
> **机器投影**：`docs/implementation/drafts/runtime-contract-alignment/event-key-boundary.draft.json`
> **状态**：草案修订；ND-06 仍未获正式裁定，ND-10 继续 OPEN。

## 1. 修订原因

P15 六字段 EventKey 候选包含 `delivery_id`。正式规范要求 DeliveryId 属于**物理投递**，
不进入逻辑身份。P16 新建修订投影，**不修改 P15 历史投影文件**（schema-closure 目录字节不变，
由 schema-closure 门禁持续校验），字段移动以 `p15_revision_diff` 机器留痕。

## 2. 修订后的边界

**逻辑 EventKey 候选（6 字段，全部逻辑语义）**

`run_id`、`execution_epoch`、`logical_occurrence_binding`、`producer_identity`、
`semantic_uniqueness_slot`、`event_specific_correlation`

**物理 Delivery Envelope（6 字段，禁止进入逻辑身份）**

`delivery_id`、`transport_attempt`、`dispatcher`、`region`、`received_at`、`routing_metadata`

## 3. 可执行验证（任务 §10.3，ACV-013）

`verify_event_key_boundary`：任一投递字段出现在 EventKey 材料中即返回 ACV-013；
独立 Python 语料 KEY-01..07 与 Rust runner 双向对齐。稳定性规则：

- DeliveryId 改变（重投递）→ EventKey 不变；
- Region/Dispatcher/Owner Generation 改变 → EventKey 不变（`logical_key_invariant`）；
- 同 Key + 同材料 → Duplicate；同 Key + 不同材料 → Conflict（P14 守卫保留）；
- 不同 Key 不能绕过 event-specific semantic uniqueness。

## 4. 未决与纪律

- 六字段中哪些真正参与最终 EventKey **派生**仍需正式规范裁定，当前仅为候选清单；
- ND-06 硬依赖 ND-03 envelope 字段闭包（`nd06_formal_completion_allowed()` 恒 false，SCV-012）；
- ND-10 的 dedupe domain/tagged material 问题不受本次修订影响，保持 OPEN，14 domain 表不变；
- 本次修订不产生 RATIFIED 标记，P15 原始草案的语义问题在投影中显式标注可追踪。
