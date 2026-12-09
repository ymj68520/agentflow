# P39 Snapshot Read Lifetime

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §5、§18.1(5)

## source

`ProtectedBootstrapObservation` 只暴露不可变解码值
（`BootstrapSnapshotView`、receipt、可选 V1 句柄）；原始 `File`
不离开 guard，`VerifiedLocalBootstrapSession` 不提供原始描述符访问器。

## previous_gap → implementation

GAP-P39-02（半程 bootstrap 读）由 `gap02` 关闭：相位序证明
generation open 与完整 decode 都在 guard 内完成，`BEFORE_GUARD_RELEASE`
在最后。Guard 释放后会话惰性化（BOV-007）；“解码后解锁再读文件”
分支不存在（BOV-038 为拒绝常量）。观察结果是自包含的，但不保证
未来仍为当前头（BOV-042）。

## actual_test

`bo01`、`bo14`、`bo15`、`gap02`、`rg11`、门 31 Q-03/Q-16。

## evidence_level

LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED

## residual_blocker

自包含观察在长事务中会变陈旧；调用方必须重新 bootstrap 或依赖
disk-head CAS（DTI-017 / BOV-041）。
