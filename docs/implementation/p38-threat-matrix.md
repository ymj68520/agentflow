# p38-12 Fault and Threat Matrix

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§13 F56/T32 属性集。
- **previous_gap**：P37 矩阵不覆盖读者侧威胁。
- **implementation**：`p38_matrix.rs` 以 RQV-001..056 1:1 生成 56 故障行
  （16 字段）与 32 威胁行（10 字段），不可达条件保留 STRUCTURAL 与显式 blocker。
- **actual_test**：p38_matrix 三个维度单测、gate Q-21/Q-22/Q-23。
- **evidence_level**：STRUCTURAL_VERIFIED 与各运行时级别混合。
- **residual_blocker**：同 UID 敌对、断电、生产线性化、分布式租约保持阻断。
