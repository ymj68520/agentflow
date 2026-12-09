# P33 主题 6：恢复证据

独立 `open` 不依赖旧进程内存（INV-P33-03）。重验 magic/version/length/digest/store identity/fence，
stream 哈希链重算、ledger 单用途索引重建。九类 `LocalRecoveryVerdict` 显式分类，损坏 fail-closed，
缺失不等于 NOT_APPLIED。
