# P28 替代提交入口闭包（INV-P28-04，PAV-023/024）

> INTERNAL DRAFT。源码：`witness.rs`、`precommit_gate.rs`、`commit_binding.rs`。

## 1. 全部提交入口的统一边界

| 入口 | P28 处置 |
|---|---|
| `TestCommitAuthority::commit_in_model` | 通用记录可用；受保护类别直接 PAV-023 拒绝 |
| `TestCommitAuthority::commit_authorization_record` | 受保护记录唯一事实门，要求 `VerifiedCommitTarget` |
| `TestCommitAuthority::issue_bound_test_witness` | 第二道独立复核（verify_committed_binding + parser） |
| `RepairTransactionLedger::commit` | 聚合 ledger 单一 swap，内部走 for_repair permit |
| `append_correction_authorized` | CorrectionAuthority + for_correction permit |
| `AuditRecorder::pre_action_durable_permitted` | admission permit + for_pre_action permit |
| 遗留 shim（execute_repair/append_correction/issue_proof） | 永久错误，不可达 |

## 2. Staged 隔离（PAV-024）

`accept_append` 只产生 staged 标记；staged 记录没有完整验证不能转化为事实。`commit_authorization_record` 在 staged 缺失时返回 `StagedRecordWithoutFullValidation`，保证 staging 与 fact 之间的隔离可执行。

## 3. 替代表面测试结论

- 非规范受保护材料无法经任何入口产生 ModelCommitFact（`full_binding_commit` 通用入口拒绝测试）；
- 历史 P27 的 parser-only 分支被 PAV-023 硬拒绝取代，编码合法但绑定错误的材料在事实之前失败；
- 通用投影提交（非受保护类别）回归全绿，证明闭包没有误伤 General 路径。

## 4. 证据与残余

P28-F23/F24、T10/T11；probe #53（target 私有）、#54、#55（fact 私有）。残余：staged 标记是内存态；通用类别仍可经通用门提交（设计如此）。
