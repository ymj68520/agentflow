# P27 Canonical 提交前强制（INV-P27-03，CB-01..10）

> INTERNAL DRAFT。源码：`precommit_gate.rs`、`witness.rs`、`stream.rs`。

## 1. 问题（previous gap）

P26 的严格 parser 门位于 `issue_bound_test_witness`：非规范记录在**取得 `ModelCommitFact` 之后**才被拒绝。witness 是第二道防线，不是提交前门；非规范材料仍可先创建 `AuditCommittedInModel` 事实。

## 2. 实现（两道独立的门）

**第一道（P27，事实之前）**
- 密封 `VerifiedPreCommitRecord`：唯一构造 `verify(binding, &ValidatedAppendIdentity, record_type, …)`，依次执行
  1. 类别必须属于受保护集合（否则 TBV-018）；
  2. `binding.require_complete()`（TBV-022）；
  3. canonical 生产器 + `classify_strict`：非规范 TBV-019、legacy 截断 TBV-020、unknown TBV-021、非法 SAV 码 TBV-019；
  4. 内嵌 commitment 与 binding 重算值逐字符相等（TBV-022），杜绝提交后重绑定（TBV-023）。
- `TestCommitAuthority::commit_authorization_record(stream, request, &verified)`：以活流记录交叉校验后才插入事实；非法材料无法产生 `MODEL_COMMIT_FACT_CREATED`。
- 通用 `commit_in_model` 对受保护类别同样加 parser 门（TBV-019），防止绕开专用入口。

**第二道（P26 保留，事实之后）**
- `issue_bound_test_witness` 的 `verify_committed_binding` + `parse_bound_v2_key` 继续有效（ECV-019/CPC-003），作为独立复核层。

## 3. 记录分类（规范 §9.3）

| 分类 | 处置 |
|---|---|
| Legacy 历史记录 | 只读兼容，不参与新授权（TBV-020） |
| General 审计投影 | 通用 append，不要求 canonical |
| Primary-evidence-sufficient | 既有 evidence 路径 |
| 新受保护授权记录（backfill/correction/pre-action） | 必须经 VerifiedPreCommitRecord |

## 4. 证据

`canonical_precommit.rs` 8 项（合法密封、非法身份、类别拒绝、legacy、事实前置拦截、通用入口拦截、witness 第二层、unknown 版本）；F 组 oracle 10 case；P27-F19..F23、T13/T14；probe #45。

## 5. 剩余阻断

legacy String 生成器保留用于历史读取；V3 commitment 无证据不引入；类别词汇非 wire 冻结。
