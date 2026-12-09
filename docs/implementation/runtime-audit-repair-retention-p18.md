# Audit Repair / Correction / Legal Hold 与故障矩阵（P18）

> **文档编号**：AF-REPAIR-RETENTION-P18@1
> **日期**：2026-11-06
> **机器投影**：`repair-retention.draft.json`（含 18 行故障矩阵）
> **真实测试**：`af-audit-runtime/tests/repair_retention.rs`（5 测试）、`crash_matrix.rs`（3 测试）
> **纪律**：append-only 不可破；修复不制造 Primary Evidence；Legal Hold 是独立权威。

## 1. Repair / Backfill（任务 §10）

修复权威只能是**已存在且可验证的 Primary Security Evidence**：

- `plan_repair` 对空 evidence 返回 AUV-013，禁止以未验证 narrative 反造证据；
- `execute_repair` 永远在当前 head **追加** backfill 记录，不向历史 seq 位置插入、不重算历史链；
- 同 backfill 键重复执行幂等（`newly_appended=false`，不产生第二条冲突历史）；
- Repair 不批准此前被拒绝的 action，不改变历史 PolicyDecision/Grant；
- Missing evidence 阻断、Conflicting evidence 隔离/阻断（幂等材料冲突由 stream 层 AUV-005 兜底）。

正式 backfill 机器语义未裁定，本轮不冻结公开规则，只验证结构不变量。

## 2. Audit Correction Record（任务 §11）

`AuditCorrectionRecordCandidate` 作为**新记录**入链：

- 原 Record 不删除、不覆盖（测试比对原 digest 不变）；
- correction 自身进入后续 hash chain（record_type=`AUDIT_CORRECTION`）；
- 必须指向同 stream 存在的 seq，且带 `authorized:` 上下文，否则 AUV-014；
- 不使 Primary Evidence 内容发生变化，不跨 stream 修正以绕过授权边界。

## 3. Legal Hold / Retention（任务 §12）

- `LegalHoldAuthorityCandidate` 是独立 authority object，不是 audit record 上的可变字段；
- place/release 必须带 `legal-hold-authority:` 来源，否则 AUV-015；
- Hold 激活时 cleanup decision 被拒（AUV-015）；search index 丢弃重建（`AuditProjection::rebuild`）不解除 Hold；
- Hold 不修改 Journal；retention 不允许以破坏 hash chain 的方式静默删除。
- 法规保留年限、司法辖区义务、删除时机、WORM 认证、生产签名解除规则全部**缺源/阻断**，本轮不规定。

## 4. Search Index 重建（任务 §8.3/§12.2）

`AuditProjection` 是纯派生视图：`from_stream` 与 `rebuild` 结果相等；
index 只保存 evidence kind → seq 列表，可随时丢弃重建，重建不触碰 stream 与 hold。

## 5. 18 行故障矩阵（任务 §16）

`FAULT_MATRIX` F01-F18 每行含九属性（fault_point / primary_evidence_state / audit_state /
protected_action_state / recovery_action / allowed / forbidden / invariant / test_reference）。
关键硬边界：

- F08 recorder 不可用 → AUV-011，受保护动作计数为零，禁止与 policy denial 混淆；
- F15 无可信 anchor → 只允许 UNVERIFIED_WITHOUT_TRUSTED_ANCHOR，禁止 TAMPER_PROOF；
- F18 owner takeover → audit history 不变，禁止借 takeover 获得 effect 权限；
- 全部故障为确定性注入，无 sleep、网络故障或随机竞态；每行 test_reference 指向真实测试。
