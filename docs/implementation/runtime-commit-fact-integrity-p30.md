# P30 提交事实聚合一致性（runtime-commit-fact-integrity）

> INTERNAL DRAFT / NON-NORMATIVE。INV-P30-02。

## 1. 统一工作集

`CommitAuthorityWorkingSet` 私有字段：`facts`、`generation`、`staged`、
`fact_domains`、`protected_index`、`transaction_index`。受保护提交把事实、能力域、
幂等索引、事务索引建在同一候选上，经 `validate_candidate` 后单次 swap。

## 2. 双向完整性扫描

`verify_aggregate_integrity` 同时执行：

- 正向：每个 protected_index 必须指向存在的 fact，键三元组与 fact 一致，
  且对应 generation 拥有 domain（TIV-009/010/012）。
- 反向：每个 fact_domains generation 必须有 fact、protected_index、
  transaction_index（TIV-010/011/023）。
- 事务索引：每个 transaction_index 必须解析到已提交 generation。

## 3. CF 场景

- CF-01 事实创建前置失败 → TIV-014，零事实。
- CF-02/11 domain 缺失 → TIV-009；保护 witness 拒绝 → TIV-013；恢复视图
  FactWithoutDomain → RECOVERY_REQUIRED。
- CF-03/10 索引缺失 → TIV-010。
- CF-05/12 悬空索引（fact 被移除）→ TIV-012，恢复视图 IndexWithoutFact。
- CF-06 同事务异材料 → PCV-024；CF-07 异域重投不覆盖原 domain。
- CF-08 保护 witness 必须见 domain；未知 generation → TIV-015。
- CF-09 ACK 丢失走 `commit_recovery_view` 查询，不重放。

通用事实（`commit_in_model`）仍不写 domain/index，键空间与保护事实不相交。
