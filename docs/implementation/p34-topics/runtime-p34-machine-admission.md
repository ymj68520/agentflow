# P34 主题 1：受控崩溃实验机器准入

`evaluate_crash_admission` 产出 `CrashExperimentAdmission`，九项检查按序留痕：`platform_linux`（LCR-005）、
`sandbox_root`（LCR-001，canonicalize 防穿越）、`run_identity_shape`、`run_identity_unused`（LCR-004）、
`child_executable`（LCR-003，仅 target/ 内专用二进制）、`experiment_area_owned`、`same_filesystem`、
`resource_budgets`（LCR-002）、`proc_available`（LCR-006）。裁定三态 `Admitted` / `Partial` / `Blocked`，
仅 `Admitted` 允许真实终止（`termination_allowed()`）。
硬预算 64MiB / 128 文件 / 1000 事务，与 P33 上限相等（`MAX_CRASH_* <= P33_*_CAP`），轮次上限 64；
任何 fail-closed 分支发射 LCR-001..006，不静默降级。
