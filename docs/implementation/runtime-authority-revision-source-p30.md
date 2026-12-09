# P30 当前权威修订来源（runtime-authority-revision-source）

> INTERNAL DRAFT / NON-NORMATIVE。INV-P30-03。

## 1. 密封凭证

`CurrentAuthorityRevision` 字段私有、无公开构造器，只能由
`TestAuthoritySourceRegistry::resolve_current_revision(handle)` 在活解析成功后
铸造，携带 source identity、revision 与 `TEST_ONLY_AUTHORITY_SOURCE` 标记。

调用方自报的两个相等数字不再能证明新鲜性：提交方法不接受裸 `u64`。

## 2. 提交点活解析

`commit_authorization_record` 在提交点用 registry+handle 重新解析：

- TBV-005 句柄过期 → TIV-017（CurrentRevisionAdvanced）
- TBV-006 外 registry → TIV-018（ForeignAuthorityAtCommit）
- TBV-008/009 源替换 → TIV-019
- TBV-010 store 绑定不符 → TIV-020
- TBV-001/003 等 → TIV-021（无密封凭证）

`VerifiedCommitTarget::revalidate` 现要求 `&CurrentAuthorityRevision`，
PCV-021..023 以 `BindingRejection` 保留。

## 3. AR 场景覆盖

AR-01 registry 推进后纸面相等数字仍 PCV-022；AR-02/03 吊销/收窄重发布使旧句柄
TIV-017；AR-04/05/07 外源/同源异身份 TIV-018；AR-06 旧句柄新目标 TIV-017；
AR-08 材料变更 PCV-023；AR-09 store 接管见存储合同文档；AR-10 CAS 过期
TIV-030/TIV-017。`ProductionAuthorityRoot` 保持无变体不可构造。
