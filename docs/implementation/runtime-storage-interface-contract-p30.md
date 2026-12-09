# P30 可替换存储接口合同（runtime-storage-interface-contract）

> INTERNAL DRAFT / NON-NORMATIVE。INV-P30-05/06。

## 1. 合同能力（12 项）

读当前状态/修订/owner fence；prepare 候选；CAS 比较；fence 校验；
单次 commit 发布；按事务查询；冲突检测；恢复分类；不支持耐久性上报。
`trait TransactionStateStore` 是未来后端的适配形状。

## 2. 能力矩阵

| 类 | 实现状态 |
|---|---|
| PureInMemory | 已实现（参考） |
| DeterministicSnapshotSimulation | 已实现（证据标签不同） |
| LocalFileDurableCandidate | 仅合同 |
| SqlTransactionCandidate | 仅合同 |
| MultiProcessAuthorityCandidate | 仅合同 |

## 3. 耐久性诚实性

`DurabilityClaim` 四概念（fsync_succeeded、durable_commit_ack、
process_restart_recovered、production_linearization_verified）在已实现类上
全部返回错误（TIV-029/TIV-032）。接口不提供任何成功表达这些能力的方法。

## 4. 无第二状态机

参考存储只持有事务提交记录（CAS revision + owner fence），不含工作流状态、
journal 或权威机；AR-09 owner 接管后旧 fence 写入被拒（TIV-031），
AR-10 过期 revision 返回 CAS_CONFLICT（TIV-030）。
