# P39 Lock-before-Pointer Ordering

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §4.2、§18.1(3)

## source

`durable/bootstrap.rs::read_pointer_generation` 仅在
`LocalKernelReaderGuard` 取得共享锁之后被调用；`open_head_generation`
复用同一 guard，无任何先读指针后取锁的分支。

## previous_gap → implementation

GAP-P39-01（指针/生成打开竞态）由 `gap01` 可执行确认：遗留无锁
入口在独占 writer 持锁时仍可观察。P39 关闭路径在相同条件下返回
BOV-014，且不存在“先读后锁”的成功分支（BOV-017 为拒绝常量，
`pointer_read_before_guard_successes` 恒为 0）。

## actual_test

`bo02_lock_before_pointer_ordering`、`gap01`、`br01`、
门 31 Q-02，独立 oracle C01。

## evidence_level

LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED

## residual_blocker

advisory flock 只约束协议跟随者；不跟随协议的同 UID 进程无阻塞。
