# P31 主题 8：存储合同

`TransactionStateStore` trait 维持十二能力，参考实现
`InMemoryTransactionStateStore` 仅实现 PureInMemory 与
DeterministicSnapshotSimulation 两类；LocalFile/Sql/MultiProcess 三类候选
`is_implemented()==false`。fsync、durable ACK、restart recovery、production
linearization 四类 `DurabilityClaim` 全部报错（TIV-029/032，门禁 H 组实测）。
store 只持提交记录与 CAS/fence，不定义 journal/opcode/reducer，杜绝第二状态机
（TIV-033/LIV-033）。
