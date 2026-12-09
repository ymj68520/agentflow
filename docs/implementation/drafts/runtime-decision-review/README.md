# Runtime Decision Review Drafts (P14)

> **状态：NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-05
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 注册、正式裁定或 Runtime Golden。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `candidate-comparison.draft.json` | `agentflow.internal.runtime-decision-comparison/1-draft`；`spec-check decision-review export comparison` | ND-08 状态审计、22 候选 11 轴剖面、11 组语义比较、12 决策 review 状态、ND-10 domain 分析、CE-01..CE-10、可执行探针输出 |
| `approval-packets.draft.json` | `agentflow.internal.runtime-approval-packets/1-draft`；`… export packets` | AP-01..AP-06 审批包与 22 条七分类兼容性证明、消费者事实 |
| `approval-dependency.draft.json` | `agentflow.internal.runtime-approval-dependency/1-draft`；`… export dependency` | 6 条决策间阻断边、六项可拆分性结论、外部 gate 清单、环检测结果 |
| `decision-counterexamples.draft.json` | `agentflow.internal.decision-review-oracle/1-draft`；**独立 Python** `tools/decision-review-oracle.py`（stdlib only） | 12 个反例 case（ace1/dedupe/concat/identity/edge）+ 2 个 HashV1 前缀探针，共 14 个 Rust verdict，含完整 provenance |

## 纪律

1. 所有候选均非 RATIFIED：`ratified_decisions=0`、`ratified_packets=0`；REVIEWABLE 仅表示七项
   审查条件满足，不代表用户批准。
2. 比较引擎只比较结构化 11 轴枚举与材料集合，不做 JSON 字符串差异；精确字节在缺少正式
   field_no 时标记 `NOT_EXECUTABLE_MISSING_SCHEMA` 并列出具体缺口，禁止补造编号。
3. Rust 侧只**消费** Python 期望并独立重算（`run_decision_review_oracle`）；生成器 provenance
   必须是独立 Python 工具，伪造 Rust 生成器、删除 marker、提升 freeze 资格均被 ADV-014 拒绝。
4. 全部反例字节/不变量为 EXPERIMENTAL；`spec-check decision-review` 仍要求 P10 聚合
   RELEASE_BLOCKED、MACHINE_REGISTERED=0、FIELD_CLOSED=0。
5. ND-08 的 P13 跨表面状态差异在 `status_audit` 中显式记录为 discrepancy=true，协调结果保持
   BLOCKED_MISSING_SOURCE；P13 报告 §N 的错误分类已在 P14 订正，而非修改状态字符串掩盖缺口。
