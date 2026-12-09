# P39 Bootstrap / GC Races

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §7.2、§18.1(9)

## source

GC 仍由 P37 `LocalHistoryMaintenance` 在独占 writer guard 下
执行；P39 bootstrap 共享锁与其互斥，子进程 `gc` 在竞争时稳定
返回 `KLV-001`，不 panic。

## previous_gap → implementation

BR-02/BR-09：bootstrap 持锁期间 GC plan 即被拒绝，所有 generation
文件保留；LV-07：容量压力下也不会强制 GC（BOV-051），历史移除
只能在 reader 排空后进行。P38 的 quiescence 六谓词与
`unsafe_reader_pressure_code`（RQV-046）合同原样保留（RG-08）。

## actual_test

`br02_bootstrap_vs_gc_old_generation`、
`br09_bootstrap_excludes_maintenance`、
`lv07_no_forced_gc_under_reader_pressure`、
`rg08_reader_quiescence_contract_remains`，独立 oracle D08/D13/D20。

## evidence_level

LOCAL_BOOTSTRAP_GC_EXCLUSION_VERIFIED

## residual_blocker

advisory 锁不约束敌对 unlink；GC 安全性仍以协议跟随者为前提。
