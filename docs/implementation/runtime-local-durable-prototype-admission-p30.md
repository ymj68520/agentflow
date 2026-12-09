# P30 单机 Durable 原型准入（runtime-local-durable-prototype-admission）

> INTERNAL DRAFT / NON-NORMATIVE。

## 1. 14 项复核

P29 的 `LocalDurablePrototypeAdmissionReview` 保持 14 项、三个批准位恒 false、
裁定恒为 PROTOTYPE_CONTRACT_PARTIAL；其中 transaction_boundary 项更新为引用
P30 `TransactionStateStore` 合同与内存参考实现（机器源仍缺失）。

## 2. LOCAL_DURABLE_TEST_ENVIRONMENT_CANDIDATE

`local_durable_test_environment_candidate()` 给出只读采集的本机事实（2026-11-09/10）：

- 文件系统：`/dev/sda1` ext4 rw,relatime 挂载于 `/`。
- 容量：916 GiB 总量，656 GiB 可用（25% 已用）。
- inode：61,038,592 总量，59,339,836 空闲（3% 已用）。
- 工作区属主 ymj68520:ymj68520；候选目录提议 `/tmp/af-runtime-durable-test-candidate`，
  位于仓库外，P30 不创建（测试显式断言路径不存在）。
- 资源预算：单测试进程 ≤10,000 文件、≤1 GiB 写入；进程内创建/删除。
- 需管理员批准；未批准前真实数据风险为零；无 fsync/断电/损坏实验。

## 3. 过声称守卫

`reject_environment_candidate_overclaim(true)` → TIV-034；PCV-030 预飞守卫保留。
DURABLE_BACKEND_APPROVED 在任何构建中都不可达。
