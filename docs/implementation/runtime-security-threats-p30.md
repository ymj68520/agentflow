# P30 安全威胁模型（runtime-security-threats）

> INTERNAL DRAFT。20 个威胁，全部模型内缓解；T17 显式 undefended。

## 1. 威胁分组

- 半事务（T01）、domain/index 损坏（T02/T03）：候选-交换 + 双向完整性扫描。
- 自报当前修订（T04）：密封 CurrentAuthorityRevision + 提交点活解析。
- ACK 丢失/快照陈旧不一致/易失损失冒充持久（T05-T07）：八态谱系与四级证据。
- R-B/D-C 纪律（T08/T09）：既有单聚合与 outbox 保留。
- Durable 过声称、内存冒充持久（T10/T11）：过声称守卫与四类 DurabilityClaim 全拒。
- 外源/陈旧句柄、盲重试、第二状态机、发布门翻转（T12-T16）：TIV-017/018/027/033/036。
- store 接管（T18）、材料冲突（T19）、TEST_ONLY 提权（T20）：fence、材料指纹、密封域。

## 2. 范围外

T17 进程内任意代码执行：本阶段不提供进程内隔离，任何 OS 级破坏不在模型信任边界内，
亦无测试声称覆盖；矩阵证据等级 OUT_OF_SCOPE。
