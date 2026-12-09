# p36-security-threats

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## T01..T30 威胁与缓解（矩阵摘要）

完整 30 威胁行见 `af_audit_runtime::p36_matrix::p36_threat_matrix()`，
每行携带攻击者能力、禁止行为、缓解、诊断、测试引用、证据级别与残余 blocker。

### 已闭合（本地协作作用域内）

- 重放/冲突（T01/T02/T15/T30）：持久索引三决策，DTI-010/015，进程内与跨进程双证据。
- 陈旧内存/指针竞争（T05/T09）：锁内权威磁盘头双读，DTI-017/018，px04 跨进程拒绝。
- 索引缺失/篡改（T03/T04/T22/T23）：V0 遗留裁定、V1 索引摘要与交叉验证，DTI-033/013/014。
- ACK 丢失/错误恢复回退（T10/T13）：Found/HistoryUnknown 两态，禁止 NOT_APPLIED 推断。
- 崩溃后重开（T11）：SIGKILL 后持久事实可恢复且重放幂等（px07）。
- 孤儿/回滚/双候选（T12/T17/T24）：指针唯一权威、不可变代际命名、DLV-036 覆盖拒绝。
- 伪造回执/权威漂移（T16/T25）：回执身份重算、authority revision 进入冲突决策。
- 过度声称（T21/T26/T27）：DTI-044..048 与 gate 治理字段钉死。

### 保持开放（诚实 blocker）

- T20 咨询锁绕过：同 UID 敌对进程可直接 unlink/改写沙箱文件，flock 不构成强制访问控制；
  继承 KLV-045/DTI-047，证据级别 STRUCTURAL，需要 OS 强制机制的未来阶段。
- T06/T18 文件操纵：本地 SHA-256 只检测意外修改，不认证写入者。
- T21 外部 exactly-once：本地幂等不覆盖网络/provider 副作用，DTI-044。
- 真实断电与宿主文件系统崩溃：无实验，power_loss_durability_verified=false。
- T28 前向格式：未知 magic/version 在解码前拒绝，前向兼容需单独批准。

## 故障矩阵 F52

F01..F48 与 DTI-001..048 一一对应；F49..F52 为继承的跨族执法点
（KLV-017/018/019、DLV-022）。不可诚实执行的条件（如“重放产生重复事实”，
该分支在发布前返回）标 STRUCTURAL 并附 blocker，绝不冒充运行时证据。
