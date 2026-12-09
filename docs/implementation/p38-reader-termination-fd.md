# p38-08 Reader Termination and FD Lifetime

> INTERNAL DRAFT / NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN

- **source**：§8 四种生命周期情形与 Linux flock 随最后描述符关闭释放的语义。
- **previous_gap**：dup/fork 后锁是否存活、SIGKILL 是否释放无本地证据。
- **implementation**：`dup-hold` 子命令验证 dup 共享 open file description；
  受控 SIGKILL 后内核关闭描述符释放锁；RL-06 证明一个 guard 不能释放另一个。
- **actual_test**：RL-01..RL-08、XP-06/XP-07/XP-08。
- **evidence_level**：CONTROLLED_READER_TERMINATION_OBSERVED。
- **residual_blocker**：SIGKILL 是进程生命周期证据，不是断电证据（RQV-034）。
