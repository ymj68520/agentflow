# P39 Current-Head Consistency

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §4、§18.1(2)

## source

`durable/bootstrap.rs::VerifiedLocalBootstrapSession::bootstrap_current`
在同一个共享 flock 边界内完成指针读取、generation 打开、V0/V1 解码
与索引交叉验证。

## previous_gap → implementation

无锁 `open` 可在 writer 持锁期间观察当前头（GAP-P39-01 可执行反例）。
P39 的受保护观察序列以相位令牌固化顺序：
`AFTER_BOOTSTRAP_LOCK < AFTER_POINTER_READ < AFTER_GENERATION_OPEN <
AFTER_SNAPSHAPSHOT_DECODE < BEFORE_GUARD_RELEASE`。指针回归 BOV-024、
外店 BOV-019、损坏 BOV-020/021/022/023 全部失败关闭。

## actual_test

`bo01..bo15`、`rg07`、`br05`、门 31 Q-02/Q-03/Q-13/Q-14。

## evidence_level

LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED

## residual_blocker

协议绕过者改写指针可被单调性检查捕获（BOV-024），但阻止敌对写入
本身需要 OS 强制访问控制。
