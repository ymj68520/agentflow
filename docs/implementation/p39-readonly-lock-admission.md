# P39 Read-only Lock Admission

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §6、§18.1(7)

## source

`LocalKernelReaderGuard::acquire_readonly_existing` 以
`O_RDONLY`（无 `O_CREAT`）打开既有 `writer.lock` 并取 `LOCK_SH`；
`BootstrapLockMode::ReadOnlyExisting` 是默认模式。

## previous_gap → implementation

GAP-P39-06（只读权限错配）由 RO-01..RO-12 关闭：
- 锁文件 0400 仍可共享读取（RO-02）；
- 000 权限明确 BOV-026，store 读拒绝 BOV-027，无无锁回退
  （BOV-028/BOV-050 为拒绝常量）；
- 缺锁 BOV-009 且不创建对象（RO-04/RO-11，BOV-013/BOV-031）；
- bootstrap 句柄无 live writer guard 时不能提交（RO-07，BOV-029）、
  不能跑维护（RO-08，BOV-030）。

## actual_test

`p39_readonly.rs` RO-01..RO-12、`gap06`、独立 oracle E17..E22。

## evidence_level

LOCAL_READONLY_LOCK_ADMISSION_VERIFIED

## residual_blocker

权限位是本地 UID 语义；生产环境的最小权限委托需要 OS/目录服务。
