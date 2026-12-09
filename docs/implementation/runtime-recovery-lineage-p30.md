# P30 统一恢复谱系（runtime-recovery-lineage）

> INTERNAL DRAFT / NON-NORMATIVE。INV-P30-04。

## 1. 八态词汇

NOT_PREPARED、PREPARED_ONLY、COMMITTED_IN_MODEL、COMMIT_ACK_UNKNOWN、CONFLICT、
RECOVERY_REQUIRED、VOLATILE_STATE_LOST、OUTCOME_UNKNOWN——不折叠为布尔成败。

## 2. 四级证据

PROCESS_LOCAL_MODEL、TEST_ONLY_SNAPSHOT、VOLATILE_STATE_LOST、
PRODUCTION_DURABLE_UNVERIFIED。仅前两级可支撑成功裁定；进程内快照永不等于
真实崩溃重启恢复。

## 3. 最小恢复引用

`TransactionRecoveryIdentity` 携带事务/操作/记录/stream/permit/consumption/
commit fact 身份、权威源与修订、提交状态修订、能力域；缺失平面是显式 Option，
不做默认推断。

## 4. 蕴含规则（spec §6.4）

- ACK 丢失 ≠ NOT_APPLIED：`CommitAckUnknown` 仅查询。
- 有 audit record 不蕴含 permit 已消费；有 consumption 不蕴含 witness 已签发；
  有 witness 不蕴含 admission 已提交；admission 不蕴含 action 已启动。
- provider UNKNOWN 不自动重试。
- 纯分类器 `LineageInputs::classify` 对冲突优先、易失损失、缺 domain/index、
  部分准备等情况给出确定性裁定（6 个单元测试）。
