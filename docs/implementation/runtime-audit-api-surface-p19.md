# Audit Runtime Production Surface 审计与编译期隔离（P19）

> **文档编号**：AF-API-SURFACE-P19@1
> **日期**：2026-11-06
> **机器投影**：`runtime-audit-hardening/api-surface.draft.json`
> **真实证据**：3 个 `compile_fail` doctest、`tools/release-probe/verify.sh`、`af-audit-runtime/tests/release_surface.rs`
> **纪律**：`#[doc(hidden)]` 不构成隔离；危险 API 在 release `--all-features` 下必须不可命名。

## 1. P18 风险发现

| P18 接口 | 问题 | P19 处置 |
|---|---|---|
| `pub mod fault_injection` + `#[doc(hidden)] pub fn records_mut_for_fault_injection` | 普通 release 依赖方可命名并篡改已追加历史 | 模块整体 `#[cfg(test)]`；访问器重命名 `records_mut_internal` 并 `#[cfg(test)] pub(crate)` |
| `SegmentSealCandidate::with_test_anchor(&str)` | 任意字符串即可提升可信等级 | 删除；替换为 `with_test_reference(&TrustedHeadReference)`（独立 expected head 对象） |
| `LegalHoldAuthorityCandidate::place_hold(_, &str)` | `legal-hold-authority:` 前缀可自造 | 改为七字段 `HoldAuthorityCredential` + `LegalHoldAuthorityResolver` 注册验证 |
| `execute_repair(.., request)` | 自洽 EvidenceRef 即可驱动修复 | 新增 `EvidenceAuthorityVerdict` 必选参数，低于权威等级返回 AHV-016 |

## 2. 三层编译期隔离证据

**策略 A — 私有接口 + crate 内测试**：故障注入仅存在于 `#[cfg(test)]` 编译产物；`fault_injection.rs` 内含 `#[cfg(test)] mod tests` 直接覆盖五类篡改。

**策略 B — 不可变测试输入 + 只读验证器**：新增 `AuditStream::verify_record_material(key, records)` 纯函数。集成测试（`integrity_chain.rs`、af-spec runner）构造**独立的损坏 record 副本**送入验证器，原链保持不可变；生产 API 不暴露任何历史修改路径。

**策略 C — 独立测试 Harness**：`tools/release-probe/` 下两个脱离 workspace（自带 `[workspace]` 表）的探针 crate：
- `allowed`：使用 append/verify/projection 公共面，必须构建成功；
- `denied`：尝试四类危险调用，必须编译失败；`verify.sh` 断言失败性质为 E0603/E0624/E0599/E0605（可见性/名称解析），缺依赖或环境错误不算隔离成功。

实测 denied 探针输出：`E0603 module fault_injection is private`、`E0624 method records_mut_internal is private`、
`E0599 no method named with_test_anchor`、`E0605 non-primitive cast`（AuditSeq 无原始转换）。

## 3. API Surface Inventory（任务 §3.1 十属性投影）

Release 可达清单（投影完整字段）仅含：PrimaryEvidenceRef、AuditStream::{append, verify_chain, verify_record_material, records}、
SnapshotEvidenceResolver/AuthoritySnapshot、ProtectedActionMachine、TrustedHeadReference::new_test_reference、
LegalHoldAuthorityResolver、SegmentSealCandidate::with_test_reference。

Release 不可达：fault_injection 整个模块、records_mut_internal、with_test_anchor、任何 raw record/genesis/head 突变。
`--all-features` 不改变可见性（crate 无 features，且无 test-support feature 泄漏路径）。

## 4. 正常 API 不回归

`allowed` 探针与全部既有集成测试证明 append/CAS/verify/projection/rebuild 公共行为保持；
P18 的 10 个测试文件经策略 B 改造后测试数量不减反增（83 集成测试 + 3 doctest）。
