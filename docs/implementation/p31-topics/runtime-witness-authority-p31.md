# P31 主题 4：Witness 权威统一

`TestCommitAuthority::is_protected_fact` 用三张受控表（protected_index、
fact_domains、transaction_index）做失败关闭判定，任一命中即受保护；domain 缺失
时旧 `issue_test_witness` 返回新增 PBV-022，保护发行者返回 TIV-013。普通事实不在
三表中，历史普通 witness 不回归。cf11 验证 domain 移除后两入口都拒绝；cf12 验证
protected_index 与 domain 同时移除后仍由 transaction_index 失败关闭（堵 §4.1 的
索引缺失误分类）。生产提升恒 PBV-013，`production_durable_witness` 永不成功。
