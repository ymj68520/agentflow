# p38-13 Release API Compatibility

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§16 探针 168→180、§21 冻结面。
- **previous_gap**：新读者面的私有边界需独立编译负例。
- **implementation**：denied crate 新增 #169..#180（私有字段 E0616、私有模块
  E0603、缺失方法 E0599）；verify-independent 期望升至 180；语义覆盖 180 行。
- **actual_test**：verify.sh PASS、180/180 独立验证、0 环境错误。
- **evidence_level**：PRIVATE_BOUNDARY_COMPILE_VERIFIED / ENCAPSULATION_PRIVATE_HELPER。
- **residual_blocker**：公开运行时 API 的安全性由 RD/RQ/RL/FU/RC/RR 运行时负例补证。
