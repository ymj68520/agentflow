# p36-cross-process-stale-state

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 独立进程证据模型

`src/bin/p36_tx_child.rs` 是行协议子进程，子命令 `head / commit /
commit-wait / query`，输出 `P36_HEAD / P36_COMMIT / P36_PUBLISHED /
P36_QUERY / P36_ERROR`。每个子进程独立打开沙箱、独立获取内核守卫，
不共享任何父进程内存。

## 证据级别

| 级别 | 案例 | 内容 |
|---|---|---|
| LOCAL_CROSS_PROCESS_REVALIDATION_VERIFIED | px01..px06、oracle F/D/E 进程组 | 新鲜进程的链提交、重放、冲突、陈旧修订、查询 |
| RUNTIME_TERMINATION | px07 | `commit-wait` 打印 P36_PUBLISHED 后受控 SIGKILL（signal=9），新进程重放成功且代际不增 |
| STRUCTURAL_VERIFIED | 矩阵 T20/T26 | 敌对同 UID 与断电声称保持 BLOCKED/UNVERIFIED |

## SIGKILL 不是断电证据

px07 中提交在 SIGKILL 前已完成全部 sync/rename（子进程先打印
P36_PUBLISHED 再阻塞 stdin），因此它证明的是“进程生命周期终止后
持久事实可恢复且重放幂等”。真实断电、宿主文件系统崩溃、部分页面写回
均未实验，DTI-046 与 gate 字段 `power_loss_durability_verified=false`
钉死该非声称。

## 测试合同

- 子进程二进制经 Cargo.toml 显式 `[[bin]]` 注册，测试通过
  `AF_P36_TX_CHILD_EXE` 或 target profile 兄弟路径解析。
- 全部沙箱位于 gitignored `target/p36-durable-tx` 与
  `target/p36-oracle-sandbox`，仓库目录零写入。
