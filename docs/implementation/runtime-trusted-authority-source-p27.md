# P27 可信权威来源（INV-P27-01）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN。源码：`authority_source.rs`、`freshness.rs::verify_source`。

## 1. 问题（source → previous gap）

P26 的 `AuthoritySnapshot::new(rev)` 是 pub 构造，`marker`/`revision` 为 pub 字段，`AuthorityObject` 全字段 pub，`GrantAuthorityBinding` 也是字面量结构。调用方可以构造一份自带 Active grant 的 snapshot，再构造字段完全匹配的 binding；`CommitAuthorityGuard::check` 只验证这两份**调用方自持材料**的字段相等性。`SELF_CONSISTENT != AUTHORITATIVE`：相等性不构成来源证明。

## 2. 实现

- **四级来源** `AuthorityProvenanceLevel`：`CALLER_SUPPLIED_SNAPSHOT < SNAPSHOT_SELF_CONSISTENT < TEST_AUTHORITY_SOURCE_RESOLVED < CURRENT_AUTHORITY_REVISION_VERIFIED`，仅末级可授权提交。
- **TEST_ONLY 来源** `TestAuthoritySourceRegistry`：拥有单调 `current_revision` 与已发布 snapshot 序列；`publish` 是修订号唯一推进点；`bind_store_instance` 建立来源↔store 绑定。
- **密封 handle** `VerifiedAuthoritySnapshotHandle`（私有字段、无字面量构造、非 Clone）：仅 `issue_handle` 可签发；`resolve_current` 同时校验来源身份、TEST_ONLY 标记、修订号是否仍为当前值。旧 handle 在重新发布后解析失败（TBV-005），外来 registry 的 handle 失败（TBV-006）。
- **不可构造的生产根** `ProductionAuthorityRoot` 是无变体枚举；`claim()` 永远返回 TBV-007。
- **密封 binding** `GrantAuthorityBinding` 字段收窄为 `pub(crate)`：`for_trusted_source(handle, …)` 把修订号钉在 handle 上；`untrusted_caller_supplied(…)` 仅供负例表达自供材料，来源守卫以 TBV-001 拒绝。
- **提交点顺序**：`InMemoryTransactionBackend::run` 先 `CommitAuthorityGuard::verify_source`（TBV 族），再 `CommitAuthorityGuard::check`（ECV 族），最后单一 clone-and-swap。

## 3. 证据

- 测试：`trusted_authority.rs` 11 项（四级顺序、未注册、stale、foreign、生产根、store 绑定、自洽非权威、可信/不可信 binding、修订自增）；
- oracle：A/B/C 组共 34 case；矩阵 P27-F01..F12、P27-T01..T07；
- probe：#37–#41、#48 编译负例；门禁 `trusted-boundary-transaction` 模型校验 0 错误。

## 4. 剩余阻断

生产权威根不存在；跨进程 TOCTOU 无法在单进程模型内线性化；Safety Overlay 的机器合同（TBV-012）仍需独立规范。
