# P30 消费/追加原子性（runtime-consumption-append-atomicity）

> INTERNAL DRAFT / NON-NORMATIVE。模型级单进程事务原子性，不含崩溃/文件系统/分布式保证。

## 1. 十阶段流水线

`TransactionFaultStage` 定义确定性注入点：
VALIDATE_REQUEST → RESOLVE_AUTHORITY → VERIFY_PERMIT → PREPARE_CANDIDATE →
RECORD_CONSUMPTION → APPEND_RECORD → BUILD_COMMIT_FACT → UPDATE_INDEX →
PUBLISH_MODEL_STATE → RETURN_ACK。

前九个阶段全部为**发布前**阶段：故障返回时正式所有者保持调用前状态；仅
RETURN_ACK 可能在提交后生效。

## 2. 候选-交换算法

`publish_protected_append`：

1. 请求形状/域解析/绑定校验（P29 优先级：域 → 单用途 → 幂等 → 完整校验）。
2. 克隆 ledger 与 stream 为候选；在候选上暂存消费记录、执行受保护追加。
3. 完整性校验：消费事实、单用途索引、stream 记录序列三者一致。
4. 单次赋值发布两个所有者；任何前置错误都丢弃候选。

## 3. AT 反例与断言

| 场景 | 诊断 | 无突变断言 |
|---|---|---|
| AT-01 校验成功但追加前失败 | TIV-003 | stream/ledger 均 0 |
| AT-02 消费候选成功、追加失败 | TIV-005 | stream/ledger 均 0 |
| AT-03 追加候选成功、索引失败 | TIV-004 | stream/ledger 均 0 |
| AT-04 head CAS 冲突 | TIV-005/PCV-020 | 无新增 |
| AT-05 同 permit 异材料 | TIV-006 | 仅首条事实 |
| AT-06 同记录异 permit | TIV-006 | 仅首条事实 |
| AT-07 同事务异操作 | PCV-013 | 无第二事实 |
| AT-08 发布前交换失败 | TIV-004 | 两平面不变 |
| AT-09 提交完成 ACK 丢失 | AckLost + COMMIT_ACK_UNKNOWN | 状态已提交，重投幂等 |
| AT-10 ledger 销毁 | VOLATILE_STATE_LOST | stream 保留 |
| AT-11 stream 销毁 | RECOVERY_REQUIRED | ledger 保留 |
| AT-12 索引与事实不一致 | SNAPSHOT_INCONSISTENT | 不返回成功 |

AT-10..12 使用 `#[cfg(test)]` 损坏模拟钩子，外部发布面不可达（release probe 75-79）。
