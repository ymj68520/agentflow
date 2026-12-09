# P32 主题 12：安全威胁

`p32_matrix.rs` 给出 40 故障行（每 LSV 码一行，16 字段）与 24 威胁行，覆盖双所有者成功、shim
旁路、合同冲突、分裂发布、提交前后 panic、三元数据丢失、general 误分类、未授权 witness、跨进程
权威、durable 过声称、进程内任意代码等，全部 MODEL_VERIFIED，残留风险统一标注为进程内模型、
崩溃/文件系统/分布式原子性 BLOCKED。
