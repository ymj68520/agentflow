# P29 Commit Target 新鲜度与幂等（runtime-commit-target-freshness）

> INTERNAL DRAFT。对应 INV-P29-04 与规范 §7。

## 1. P28 缺口

`VerifiedCommitTarget` 仅钉绑 stream/seq/record key/指纹/commitment 五项；`commit_authorization_record` 无幂等索引，同一 target 可铸造两个不同 generation 的事实（审计临时反例已取证），且不记录权威修订与事务身份。

## 2. Target 增强（`commit_binding.rs`）

新增三个私有字段：

- `authority_revision: u64` —— 验证时的权威修订；
- `transaction_identity: String` —— 拥有该 target 的事务；
- `observed_head_seq: Option<u64>` —— 验证时观察到的 head。

`revalidate(stream, current_revision, transaction)` 在提交时重算活记录指纹并比较：跨事务 PCV-021、修订移动 PCV-022、材料改变/记录缺失/外来 stream PCV-023。

## 3. 提交入口增强（`witness.rs`）

- 新签名要求 `&VerifiedPermitDomain`、事务身份与当前修订；返回类型从 PAV 切换为 PCV。
- `protected_index: BTreeMap<(stream, seq, append_identity), generation>`：
  - 同 key + 同 digest：幂等返回既有 receipt（generation 不变）；
  - 同 key + 异 digest：PCV-024 冲突；
- `fact_domains` 旁表按 generation 记录 TestOnly/AuthorityIssued，通用 `commit_in_model` 不写域。
- staged 缺失返回 PCV-027；编码非法与 key 不符仍在入口失败关闭。

## 4. 历史事实有效性

正常新追加只推进 head，不使历史 target 失效：`later_appends_do_not_invalidate_historical_commit_queries` 证明历史 target 仍可 revalidate，幂等查询返回同一事实（PCV-025 仅针对非幂等的新提交请求）。

## 5. 测试与证据

`commit_freshness`（6）：钉绑字段、revalidate 三类拒绝、一 target 一事实、跨事务拒绝、陈旧修订拒绝、历史追加不影响复核。`full_binding_commit` 回归 PAV-017/018 仍在 target 构造层生效。

## 6. 剩余阻断

事务身份是模型字符串，无全局事务服务；修订与索引均为内存态；target 不提供加密锚点，wire 冻结前不跨进程承诺。
