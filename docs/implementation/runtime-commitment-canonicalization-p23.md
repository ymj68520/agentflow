# P23 Commitment 规范化（Commitment Canonicalization）

> **文档编号**：AF-COMMITMENT-CANON-P23@1
> **日期**：2026-11-07
> **机器投影**：`commitment-canonicalization.draft.json`
> **真实测试**：`tests/commitment_canonicalization.rs`（11）、oracle E 组（10）
> **纪律**：INV-P23-04——外层表示必须有确定版本、编码、解析与拒绝规则。

## 1. 选型：K-B Versioned Structured Encoding

采用版本化结构化编码（而非不透明 K-A），因为消费者需要验证版本与字段来源：
规范形式 `bound-v2:<append-identity>:<64-lowercase-hex>`，由 `parse_bound_v2_key` 严格解析。

## 2. 严格拒绝规则（SAV-016/017/018）

| 输入 | 结果 |
|---|---|
| 前后空白 | SAV-016 |
| 重复 V2 前缀 | SAV-016 |
| 旧 `bound:` key | SAV-018（legacy 只读，不可授权） |
| 未知前缀（如 bound-v9） | SAV-017 fail-closed |
| 段数 ≠ 3 / 空 append identity | SAV-016 |
| 非小写 hex / 长度 ≠ 64 / 非 hex 字符 | SAV-016 |

## 3. 分类器

`classify_strict` 返回 `CanonicalV2(ParsedCommitmentKey)` / `LegacyTruncated` /
`Unknown` / `Invalid(code)`；canonical round-trip 保证字节级一致。
不宣称 SHA-256 无碰撞；只保证非规范字符串无法通过授权门禁。
