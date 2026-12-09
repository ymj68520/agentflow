# P39 Bootstrap Lock Identity

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §4.4、§18.1(4)

## source

`kernel_reader/mod.rs::acquire_readonly_existing` 与
`acquire_existing` 对持有描述符做 `(dev,inode)` 双校验；
`durable/bootstrap.rs::assert_same_bootstrap_lock_domain` 拒绝跨域。

## previous_gap → implementation

GAP-P39-03（缺锁）→ BOV-009 且 reader 不创建对象；
GAP-P39-04（锁替换）→ 持有描述符与路径 stat 不一致时 BOV-010/012；
未知符号链接在打开前由 `symlink_metadata` 拒绝（BOV-016）。
reader 与 writer 绑定同一 `writer.lock`，门 31 Q-04/Q-05 执行确认。

## actual_test

`ro04..ro06`、`ro11`、`gap03`、`gap04`、`br14`、独立 oracle B19/B20。

## evidence_level

LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED

## residual_blocker

advisory 协议无法阻止敌对进程直接 unlink/recreate；检测到即失败关闭，
但文件系统写权限本身仍由 OS 控制。
