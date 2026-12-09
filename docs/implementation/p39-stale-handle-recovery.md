# P39 Stale-Handle Recovery

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §8、§18.1(10)

## source

bootstrap 产生的 V1 句柄是普通 `LocalDurableTransactionStore`，
其提交路径 `commit_idempotent_with_kernel_guard` 在每次提交时
重读权威指针并与句柄内存的 `disk_generation` 比较（P36 CAS）。

## previous_gap → implementation

GAP-P39-05（陈旧句柄覆盖新头）由 `gap05` 与跨进程 `br10/br11`
关闭：受保护 bootstrap 在 gen1 取得自包含观察后释放共享锁
（INV-P39-06），独立 writer 推进到 gen2，旧句柄即使拿到新的
writer guard 也被 DTI-017 拒绝（BOV-041 映射类），磁盘头不变。
bootstrap 本身从不签发写权威（RO-07/RO-08）。

## actual_test

`gap05_stale_bootstrap_handle_cannot_overwrite_new_head`、
`br10_handle_stale_after_remote_advance`、
`br11_stale_commit_leaves_new_head_intact`、
门 31 Q-15，独立 oracle C22/D15/D16。

## evidence_level

LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED

## residual_blocker

多 writer 并发的生产线性化仍需权威后端；本地只证明 disk-head
CAS 不被陈旧 bootstrap 句柄绕过。
