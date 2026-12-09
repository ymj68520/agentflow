# P22 完整宽度承诺（Full-width Commitment）

> **文档编号**：AF-COMMITMENT-FULLWIDTH-P22@1
> **日期**：2026-11-06
> **机器投影**：`commitment-integrity.draft.json`
> **真实测试**：`tests/precommit_binding.rs`（13）、oracle A 组（8）
> **纪律**：INV-P22-01——已提交材料必须承诺完整预提交身份。

## 1. 源码事实审计（TRUNCATED_COMMITMENT_CONFIRMED）

P21 `commitment_short()` 取 `commitment().chars().take(16)`，即 16 个十六进制字符 = **64 位**信息；
`bound_idempotency_key()` 使用该截断值。完整 SHA-256 为 64 hex = 256 位。
结论：截断属实，两个不同绑定可能共享 16 字符前缀，截断键不能作为唯一安全身份。

## 2. P22 修复（V2 full-width）

- 新 `bound_idempotency_key()` 前缀 `bound-v2:`，内嵌**完整 64 hex** 承诺；
- 旧 `legacy_bound_idempotency_key()` 保留 `bound:` + 16 字符，仅供历史只读；
- `require_full_width()` 守卫：短于 64 hex 即 CPC-001；
- `verify_committed_binding()` 拒绝 legacy key 通过 V2 gate（CPC-003）并复核内嵌宽度；
- 承诺仍走 P18 长度前缀帧哈希，record digest 算法零修改，无新 HashV1 domain。

## 3. 编码无歧义

13 个字段各自独立成帧（tag/length/value），schema version 入帧；
append identity 中出现冒号不产生歧义（实测 `action-sep` 用例）；
不使用 `prefix + key + digest` 裸拼接。

## 4. 合成反例（非暴力碰撞搜索）

`synthetic_same_prefix_digest_*` 用确定性构造说明：截断 token 恒为 64 位信息上界，
完整承诺对任一字段变化敏感；明确不宣称密码学无碰撞已证明。
