# P34 主题 5：受控子进程终止实验台

`LocalCrashExperimentSupervisor` 经 `spawn_writer` / `spawn_writer_reopen` / `spawn_recovery` 拉起专用子二进制，
以 `wait_for_phase` 对齐 15 屏障后，仅对**本 run 拥有**的子进程调用 `terminate_verified`（受控 `Child::kill`），
非拥有目标 LCR-008、已退出 LCR-009、令牌不符 LCR-010。真实终止只在显式 `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
或门禁专用进程内执行，普通测试诚实看到 NOT_RUN/BLOCKED，不伪造通过；oracle 中 27 个 child_termination 用例
在此模式下真跑。受控 SIGKILL 永远不映射为断电、宿主文件系统崩溃或生产持久性证据。
