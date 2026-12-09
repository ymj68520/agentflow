# P32 主题 6：受保护事实三态分类

`CommitFactProtectionClass { Protected, General, Unknown }` 作为
`CommitAuthorityWorkingSet.protection_class` 与事实在同一候选共同提交，由不可变 record category
权威派生，不依赖可丢失索引。UNKNOWN 默认且失败关闭；witness 签发对 UNKNOWN 返回 PBV-022/LSV-014。
fc01/fc07/fc_unknown 覆盖健康、类丢失失败关闭与未知 generation。
