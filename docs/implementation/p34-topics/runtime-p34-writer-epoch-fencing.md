# P34 主题 7：写者纪元栅栏

`LocalWriterEpoch(u64)` 为私有字段元组结构，外部只能经 `initial` / `from_u64` / `as_u64` 访问，
`next` 单调递增并把溢出映射为 LCR 错误，release crate 无法铸造（probe 123 编译负例 E0603）。
提交携带纪元与指针修订双重校验：旧纪元提交 LCR-033，指针修订倒退 LCR-021，锁与指针矛盾 LCR-036；
CA-08（generation fence 变更）固定期望 `STALE_WRITER_EPOCH_REJECTED` + LCR-033。监督器接管路径有真实
运行时用例验证纪元不回退；恢复路径不重置纪元，`no_generation_reset_on_recovery` 钉住同一诊断。
