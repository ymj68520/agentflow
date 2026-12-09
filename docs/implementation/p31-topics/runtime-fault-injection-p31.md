# P31 主题 10：故障注入

故障仅为显式枚举 `TransactionFaultStage`（十阶段），不使用 sleep、线程时序或真实
进程终止。聚合路径九个子阶段故障全部零变更，仅 ReturnAck 可留下已提交状态
（`fault_may_commit`）。witness 侧损坏钩子（domain/fact/index removal、store
takeover）全部 `#[cfg(test)]`/`pub(crate)`，release 构建不可达，由 release probe
#75–79、#85–96 的 E0433/E0603/E0616/E0624 固定。panic/unwind 不注入也不声称可证。
