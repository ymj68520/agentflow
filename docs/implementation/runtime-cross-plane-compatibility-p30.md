# P30 跨平面兼容性（runtime-cross-plane-compatibility）

> INTERNAL DRAFT / NON-NORMATIVE。

## 1. 七事实平面独立性

P27 的 `SecurityFactPlane`（七平面）与 `CapabilityFactPlane`（三平面）未改动。
P30 新增的事务索引与恢复谱系是**查询视图**，不是新事实平面：

- 消费事实仍由 `PermitConsumptionLedger` 持有。
- 提交事实/domain/index 仍由 commit authority 工作集持有。
- 恢复谱系只聚合现有平面的观测，不创造状态。

## 2. 蕴含规则保持

record ⇏ consumption ⇏ witness ⇏ admission ⇏ action start 的隔离在
`LineageInputs` 分类器与八态词汇中显式编码；R-B 部分提交标记与 D-C outbox
纪律未改动，相关历史测试全绿。

## 3. 通用路径不受影响

`record_projection`（PRIMARY_EVIDENCE_PROJECTION）等通用记录不经过保护索引；
`commit_in_model` 不写 domain/protected_index；混合提交的完整性扫描保持干净。
