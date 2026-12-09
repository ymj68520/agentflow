# P39 Bootstrap Entry Inventory

> INTERNAL DRAFT / LOCAL_PROTOTYPE / NOT_WIRE / RELEASE_BLOCKED
> 授权：AF-PHASE-P39-EXECUTION@1 §3、§18.1(1)

## source

受保护入口 `VerifiedLocalBootstrapSession`、顶层 `protected_bootstrap`
与两个分类器位于 `crates/af-audit-runtime/src/durable/bootstrap.rs`；
只读/既有对象锁入口位于 `kernel_reader/mod.rs`
（`acquire_readonly_existing`、`acquire_existing`）。完整十六字段审计见
[`P39-BOOTSTRAP-RELEASE-ENTRY-INVENTORY.md`](./P39-BOOTSTRAP-RELEASE-ENTRY-INVENTORY.md)。

## previous_gap → implementation

P38 之前当前头恢复只有两个无锁 `open`（BOOTSTRAP_ONLY）。P39 新增：
- `attempt_unprotected_bootstrap` 恒返回 BOV-002；
- 空/预备/就绪/缺锁四态 admission 分类；
- 受保护会话强制 existing-object 共享锁，reader 不得创建锁对象。

## actual_test

`bo03..bo06`、`bo16`、`rg12`、库单测
`empty_and_prepared_store_admission_needs_no_lock`、
`committed_head_without_lock_is_lock_object_missing`。

## evidence_level

STRUCTURAL_VERIFIED / LOCAL_READONLY_LOCK_ADMISSION_VERIFIED

## residual_blocker

遗留 `open` 的无锁暴露保留给历史契约，并发观察必须走受保护入口；
敌对同 UID 绕过需 OS MAC（BOV-053）。
