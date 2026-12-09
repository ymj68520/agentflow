# P34 主题 3：F48/T28 故障与威胁矩阵

`p34_matrix.rs` 内置 48 故障行（P34-F01..F48）与 28 威胁行（P34-T01..T28），每行携带确定性 LCR 期望诊断与
缓解说明；故障码覆盖 LCR-001..048 全表无重复。矩阵是模型校验 Rule 1 的输入：维度不符或出现非 LCR 前缀即判
`HistoricalArtifactMutationRejected`。末行 T28 固定治理缓解——四计数保持 0、LCR-048 钉住 RELEASE_BLOCKED。
矩阵随 `local-crash-recovery-fencing` 门禁在 af-spec 侧重验，不依赖运行时文件输出。
