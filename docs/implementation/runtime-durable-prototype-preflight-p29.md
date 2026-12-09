# P29 Durable 原型准入审查（runtime-durable-prototype-preflight）

> INTERNAL DRAFT。审查不是后端授权；不实施任何存储后端、fsync 或跨进程能力。

## 1. 审查结构（`LocalDurablePrototypeAdmissionReview`）

`local_durable_prototype_admission_review()` 返回 14 项 `LocalDurableAdmissionItem`，每项带六态证据标签：

1. storage_backend_candidate（ModelVerified，未实现）
2. state_ownership（MachineSourceMissing）
3. transaction_boundary（MachineSourceMissing）
4. cas_revision_and_fence（MachineSourceMissing）
5. commit_ack_semantics（ProductionEvidenceBlocked）
6. crash_restart_rules（EnvironmentEvidenceMissing，emergency_ro 历史）
7. test_directory_scope（ResourceApprovalMissing）
8. resource_budget（ResourceApprovalMissing）
9. test_data_cleanup（ModelVerified）
10. dependency_approval（ModelVerified，无新外部依赖）
11. machine_contract（MachineSourceMissing，AFIDL/ABI 未分配）
12. isolation（ModelVerified，仅测试域）
13. recovery_lineage（ProductionEvidenceBlocked）
14. approval_status（ResourceApprovalMissing）

结构另含 blockers 列表、三个布尔批准位（恒 false）与总判定。

## 2. 判定与守卫

-  blockers 非空 → `PrototypeContractPartial`（P29 恒为 PARTIAL，READY_FOR_REVIEW 不可达）；
- `reject_preflight_authorization(true)` → PCV-030；
- P27 `reject_prototype_overclaim(true)` → TBV-027 双守卫保留；
- 允许的裁定仍只有三值枚举，`DURABLE_BACKEND_APPROVED`/`PRODUCTION_DURABILITY_VERIFIED` 不可输出。

## 3. 环境审查（规范 §10.2）

仅普通只读检查：挂载 rw、487 GiB 可用、inode 空闲、CARGO_HOME、临时目录；未执行断电/fsync/rename 压测，无管理员/专用分区批准。fwq P25 ext4 emergency_ro 历史仍为开放环境证据。

## 4. 测试与证据

gate-21 模型验证断言 14 项、`machine_contract_approved == false`、PARTIAL 判定；oracle I 组 12 case；`durable-preflight.draft.json` 字节钉绑。

## 5. 剩余阻断

机器合同、专用测试目录、资源预算、崩溃/重启证据全部缺失；真实后端实施需要独立授权，不在本阶段范围。
