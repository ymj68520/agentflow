# P30 内部 API 收紧与迁移对照（runtime-p30-compatibility-readiness）

> INTERNAL DRAFT。历史诊断族零重编号；仅内部 API 收紧，附带迁移。

| 变化 | 性质 | 迁移 |
|---|---|---|
| `consume_and_append` 内部委托候选-交换驱动 | 签名不变（by-value 保留，兼容性 allow） | 无调用方改动；PCV 码不变 |
| `commit_authorization_record` 参数 `current_revision: u64` 取消 | 内部签名收紧 | 改传 `(&registry, &handle, injection)`；方法内活解析密封修订 |
| `VerifiedCommitTarget::revalidate` 改收 `&CurrentAuthorityRevision` | 内部签名收紧 | 先 `registry.resolve_current_revision(&handle)?` |
| 新增 `TransactionFaultStage` 注入参数 | 新增可选能力 | 无注入需求传 `None` |
| `TestCommitAuthority` 字段并入私有 `CommitAuthorityWorkingSet` | 字段私有化 | 经既有访问器与新恢复/扫描方法访问 |
| 新增 `transaction_index`、`commit_recovery_view`、`verify_aggregate_integrity` | 纯新增 | 无迁移 |
| `issue_protected_test_witness` 新增保护 witness 入口 | 纯新增 | 保护事实改用此入口；通用 witness 入口保留 |
| TIV-001..036 | 纯新增诊断族 | PCV/TBV/AEV/SAV/... 全部保留 |

允许的模型级声明见 `approval-readiness.draft.json`；生产级声明全部禁止。
