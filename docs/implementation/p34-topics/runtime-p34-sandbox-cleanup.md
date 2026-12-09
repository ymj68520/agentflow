# P34 主题 11：沙箱收容与故障安全清理

私有 `ensure_within` 拒绝路径穿越、符号链接与根外候选（LCR 类诊断在 038..043 段），`crash_safe_cleanup`
按 owner marker 逐文件归属清理：未知证据保留（`CleanupUnknownEvidencePreserved`，测试覆盖未知 owner
不被删除），越界路径 LCR `CleanupPathEscapesSandbox`，轮次超限 LCR `SandboxRunLimitExceeded`。
门禁 `Fixture` 实现 `Drop`，先 `safe_cleanup` 再 `remove_dir_all`，全量 26 门禁与实验模式跑完后
`target/p34-gate-sandbox/` 零残留。集成测试的 `/tmp/af-spec-p34-tamper-*` 唯一命名目录沿用 P33
篡改测试先例（创建时预清理），与门禁沙箱残留计数相互独立。
