# P39 Bootstrap / Writer Races

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §7、§18.1(8)

## source

跨进程证据全部来自独立 `p39-bootstrap-child`，同步点是
stdin/stdout 行屏障（无 sleep、无轮询）；锁竞争全部非阻塞
（`LOCK_NB`），竞争码 BOV-014/BOV-033。

## previous_gap → implementation

BR-01/BR-03：writer 持锁时 bootstrap 与独占探针被拒；
BR-04：reader 退出后 writer 立即准入；BR-05：parked bootstrap
期间 writer 无法进入；BR-07/BR-08：两个 P39 reader、P39+P38
reader 可共存；BR-10/BR-11：`stale-hold` 在 gen1 释放锁后由
独立 writer 推进到 gen2，旧句柄提交被 disk-head CAS 拒绝
（DTI-017，BOV-041 类），新头保持完整；BR-14：锁替换在下次
revalidate 时 BOV-010/012；BR-15：快照损坏在锁内解码失败 BOV-022。

## actual_test

`p39_races.rs` BR-01..BR-16；独立 oracle D07..D22（16 进程案）。

## evidence_level

LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED /
CONTROLLED_BOOTSTRAP_CHILD_RECOVERY_OBSERVED

## residual_blocker

受控 SIGKILL（BR-16）仅在 `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
下执行；未授权时诚实跳过，绝不伪造终止/断电证据。
