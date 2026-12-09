# P28 Commit / Witness / Admission 事实分离（PAV-021/022，规范 §7）

> INTERNAL DRAFT。源码：`fact_separation.rs`、`witness.rs`、`gate.rs`。

## 1. 七事实平面（P27 保留，P28 强化）

Audit Record Committed、Authorization Binding Verified、Commit Witness Issued、Admission Committed、Action Start Recorded、Provider Invocation、Outcome Observed/Unknown。每个 `SecurityFactRow` 需要独立证据引用，空引用 TBV-026 拒绝。

## 2. 新增的提交侧守卫

- **PAV-021**：commit fact 不能当作 witness——`issue_test_witness`/`issue_bound_test_witness` 仍需独立 receipt 与 binding；
- **PAV-022**：witness 不能当作 admission——mandatory gate 的 admission 事实只能由 `MandatoryActionGate` 产生；
- **PAV-023**：受保护记录不能经通用 commit 入口产生事实；
- **PAV-024**：staged 记录未经完整验证不能成为事实；
- **PAV-025**：重放必须查询已提交身份，不能重新签发已消费许可。

## 3. 必须覆盖的失败关系（规范 §7.1）

记录存在但绑定无效（PAV-015/016）、绑定有效但未提交（无事实行）、已提交未见证（无 witness 行）、已见证但 admission 拒绝（gate 失败）、admission 已提交但 action 未启动、action start 存在但 provider 未确认、provider ACK 丢失（只查询）、outcome UNKNOWN（不降级）、恢复 snapshot 不可信（TBV-005）。

## 4. 证据

`protected_identity_matrix.rs` PC-11/PC-12、`security_fact_separation.rs`（P27）、`full_binding_commit.rs`；G 组 oracle 10 case。残余：provider 平面始终外部，UNKNOWN 在无 idempotency 合同时不可外部恢复。
