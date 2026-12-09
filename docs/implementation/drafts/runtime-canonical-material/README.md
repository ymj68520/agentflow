# Runtime Canonical Material Drafts (P13)

> **状态：EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN**
> 日期：2026-11-05
> 本目录全部文件位于未注册 draft 区，不进入 `spec/idl/**`，不构成 AFIDL 注册或 Runtime Golden。

| 文件 | schema / 生成器 | 内容 |
|---|---|---|
| `preflight.draft.json` | `agentflow.internal.runtime-canonical-preflight/1-draft`；`spec-check canonical-material export preflight` | 15 envelope 字段的 C10-01..08/C11-01..07 子问题 verdict、7 轴参与矩阵（INCLUDED/EXCLUDED/UNDECIDED） |
| `normative-decisions.draft.json` | `agentflow.internal.runtime-normative-decisions/1-draft`；`… export decisions` | ND-01..ND-12 决策包（候选/影响/授权，ratified=0）与十阶段依赖 DAG |
| `draft-encoding-oracle.json` | `agentflow.internal.draft-encoding-oracle/1-draft`；**独立 Python** `tools/draft-canonical-oracle.py`（stdlib only） | 9 个编码 case（5 正 4 负）+ 3 个 HashV1 domain probe，含完整 provenance |

## 纪律

1. Rust 侧只**消费** Python expected 并用 `af_core::encode`/`hash_v1` 重算比对
   （`run_draft_encoding_oracle`），禁止读取 Rust 编码器输出反生成 expected。
2. 实验编码器仅接受 ACE1 原语字段；复合业务 schema 返回 DRAFT_ENCODING_BLOCKED（EPV-003），
   禁止 placeholder/Any/默认 null/删字段/Debug 格式凑完整 payload。
3. 篡改 expected、删除 status marker、伪造 Rust 生成器 provenance 均被 Runner 拒绝（EPV-007 等）。
4. 即使全部实验通过，`spec-check canonical-material` 仍要求 P10 聚合为 RELEASE_BLOCKED。
