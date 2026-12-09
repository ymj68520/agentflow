# P32 主题 7：Witness 失败关闭

四个 witness 入口（test/protected/bound/production）统一走权威分类：PROTECTED 需 domain 且
三信号一致，GENERAL 不得携带受保护元数据，UNKNOWN 拒绝。production 恒 PBV-013。三索引同时
丢失时，只要权威 class 仍在即正确分类；class 也丢失则 UNKNOWN 拒绝（fc07），不回退 general。
