# 本次会话汇总

本会话的可核对工作是 Round 14。磁盘上有 Round 1（`TERMINAL-REPORT.md`）到 Round 14 的终端报告。没有 Round 15–22 的报告，也没有一份可核对的「第 1 轮到第 22 轮」编号账。下面不把未保存的轮次补成 22 轮。失败运行不记为通过。

完整证据仍是 `ROUND14-TERMINAL-REPORT.md` 和 `round14-logs/`。本文件只汇总，不替代原始日志。

## 边界

- `RELEASE_READINESS=RELEASE_BLOCKED`
- `FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
- `P49-B=NOT_AUTHORIZED`
- 正式世代仍是 workspace0019。开发树 `PENDING_FULL_REGRESSION`。
- 跨进程语义回放 `BLOCKED`。同 Run 新输入 `BLOCKED_USE_FOLLOWUP_RUN`。
- 未改 `Cargo.lock`。无新依赖，无 `unsafe`，无 commit / push。
- 未跑 workspace 测试、spec-check、全量 Oracle、288 probes、全工作区 clippy、release。
- 13 opcode、22 journal event、11 runtime command、5 internal decision、14 hash domain 未增加。
- `REDUCER_CLOSURE_REVISION` 现为 `reference-reducer-closure@4`。`@1` / `@2` / `@3` 拒绝回放。不是新事件，也不是新 hash 域。

## 十项裁定

| 裁定 | 状态 | 本会话可核对的要点 |
| --- | --- | --- |
| NESTED_ITERATE | TESTED | 有限推进不是死锁。Turn 6 关闭，索引只退休一次。 |
| ITERATION_RETIREMENT | TESTED | 空集合拒绝；单项一次调用；十二项按索引各一次。 |
| LOOP_CARRY_ISOLATION | TESTED | `local` 不能逃出循环。外层 item 与内层 observation 不混用。 |
| NATIVE_BOUNDED_WHILE | TESTED | `IterateBody::While`。不是第 14 个 opcode，也不是编译期展开。 |
| CUSTOM_LOOP_HARNESS | TESTED | 用户图可组合 foreach、while、模块和 Model→Tool。 |
| PROFILE_VERSION_BINDING | TESTED | 组件级原密封。循环展开和模块展开都不按轮改写版本。 |
| GRAPH_EDIT_INTEGRITY | TESTED | 数据边不清除 sequence children。Undo / redo / 删除引用分开取证。 |
| LOOP_VISUAL_DEBUGGING | TESTED | 观察读真实投影。foreach 的 `guards` 为空；while 的 guard 非空。 |
| REDUCER_REPLAY_COMPATIBILITY | TESTED | 进程内 Live、Full Replay、Checkpoint-tail。跨进程仍 BLOCKED。 |
| TARGETED_ACCEPTANCE | TESTED | 只跑定向测试。零命中和首次失败都不算通过。 |

## 本会话后段实际轮次

这些是本会话后段新做或补记的定向轮。更早的 Chrome 场景和图编辑修复已在终端报告里，这里不重跑、也不改写成新通过。

1. 两轮 Observation。Guard `0:true`、`1:true`、`2:false`。八次调用后停止。首次失败不是通过。通过日志 `round14_while_rounds.txt`，exit 0，0.826 秒。
2. While 输出端口。后续节点读到 `seen:go`。`local` 仍不能外读。首次即通过。`round14_while_output.txt`，exit 0，24.786 秒。
3. Reducer `@4`。`@1`/`@2`/`@3` 拒绝。while-output 的 live 与 replay 同为 `fd576c107c73b8ec09a4c8c78aadf99ba572b1db268a7fc6f2474c106af45046`。`round14_reducer_revision.txt`，exit 0，9.912 秒。
4. 外层 foreach、内层 while。`alpha` / `beta` 各一轮 Model→Tool。三次失败不是通过。通过运行 0.968 秒。`round14_foreach_while_reason.txt`。
5. 编译期展开后的 Profile。`model-s1` / `model-s2` 共用 `round-seal@1.0.0`。不同版本被拒绝，不按轮改写。编译失败不是通过。通过运行 1.373 秒。`round14_profile_loop.txt`。
6. 空集合与单项。空常量 foreach 在运行前拒绝，代码 `empty_loop`。单项 `solo` 一次调用，occurrence `op2:iter.0`。首次即通过，0.934 秒。`round14_foreach_bounds.txt`。
7. 模块展开后的 Profile。`left__model` / `right__model` 共用同一密封。`round-seal@2.0.0` 在展开前拒绝。首次断言失败不是通过。通过运行 0.880 秒。`round14_profile_module.txt`。

## 仍不声称

- 跨进程语义回放。
- 全工作区回归和发布。
- 按轮单独铸造 Profile seal。现有合同是组件级原密封，冲突版本拒绝。
- 有限推进未完成不是永久死锁。
- 编译期展开不是原生 while。
- 嵌套 foreach 的 Chrome 观察没有 while guard。那是 foreach，不是 while。
