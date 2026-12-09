# P33 主题 2：本地文件 Store

`LocalFileTransactionStorePrototype` 复用 P32 的 `ProtectedAppendState` 单一所有权（INV-P33-01），
不重建工作流状态机。仅持久化 stream + permit consumption + 幂等索引 + revision；Commit Fact/Witness/Admission
保持独立未提升平面，恢复不自动生成。文件操作全部经 `ensure_within` 沙箱校验。
