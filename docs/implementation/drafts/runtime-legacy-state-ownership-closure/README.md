# runtime-legacy-state-ownership-closure（P32 第 24 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 门禁命令：`spec-check legacy-state-ownership-closure`

## 目录内容（10 文件）

- `legacy-state-ownership-oracle.json`：独立 Python oracle 语料，152 case（A16 B18 C18 D16 E16 F14 G14 H14 I14 J12），24 RUNTIME + 128 STRUCTURAL，全部 freeze BLOCKED，无 GOLDEN_FROZEN；生成器 `tools/legacy-state-ownership-oracle.py`，`python3 -I` 可复现。
- 8 份 `.draft.json` 投影：legacy-entry-migration、protected-state-ownership、single-publication、protected-fact-classification、witness-fail-closed、unwind-recovery、durable-prototype-admission、approval-readiness。
- 本 README。

## 决定性机器属性

- `legacy_dual_owner_success_entries = 0`（validator 运行时实际调用旧双 `&mut` 入口验证返回 LSV-001 且零变更）
- `single_publication_fully_closed_across_all_entries = true`
- `protected_fact_unknown_fallback = "REJECT"`
- `historical_contract_conflicts = 0`
- `panic_unwind_evidence_level = "PRE_PUBLICATION_UNWIND_MODEL_VERIFIED"`

历史 P18–P31 草稿目录与 oracle 字节不变；本目录为 P32 新增。投影由 `spec-check … export <kind>` 生成并经门禁字节比对，手工改投影会在不改变 Rust 的情况下导致 drift 失败。
