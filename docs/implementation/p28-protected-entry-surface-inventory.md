# P28 Protected Entry Surface Inventory（P28-PROTECTED-ENTRY-SURFACE-INVENTORY）

> 文档编号：AF-P28-ENTRY-INVENTORY@1，日期：2026-11-09
> 方法：仅依据源码与可执行反例；无 UNVERIFIED 默认为安全的入口。纪律：INTERNAL DRAFT / NON-NORMATIVE。

## 0. 审计结论摘要

| 缺口 | 真实性 | 证据 |
|---|---|---|
| GAP-1：`ProtectedAppendPermit::explicit` 任意字符串自授权 | **真实 P0** | `stream.rs:222` 为 `pub`，仅校验类别成员与引用非空；无 proof/operation/stream/revision 绑定，release 依赖方可直接产出三类受保护写许可 |
| GAP-2：受保护 Model Commit 只做编码校验 | **真实 P0** | `witness.rs::commit_in_model` 对受保护类别仅 `parse_bound_v2_key`；`VerifiedPreCommitRecord` 不绑定目标 stream/seq，可跨记录重用；`commit_authorization_record` 只比对 key 字符串 |

## 1. 逐入口矩阵

| entry_id | symbol | visibility | caller | operation_category | authority_source | permit_source | binding_requirement | state_owner | mutation_boundary | commit_fact_reachability | bypass_status | test_reference |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| E-01 | `ProtectedAppendPermit::for_repair` | pub(crate) | `RepairTransactionLedger::commit` | AUDIT_BACKFILL | RepairAuthorityProof | proof_id 绑定 | proof→operation→stream 一致 | RepairTransactionLedger | ledger clone-and-swap | 经 commit fact 路径 | 封闭（P27） | repair_identity |
| E-02 | `ProtectedAppendPermit::for_correction` | pub(crate) | `append_correction_authorized` | AUDIT_CORRECTION | CorrectionAuthority（target stream/seq/evidence/revision） | authority_id 绑定 | target seq 存在性已校验 | AuditStream | 单次 append | 经通用 commit | 封闭（P20/P27） | repair_retention |
| E-03 | `ProtectedAppendPermit::for_pre_action` | pub(crate) | `AuditRecorder::pre_action_durable_permitted` | PRE_ACTION_DURABLE | ActionAdmissionPermit | permit_id 绑定 | gate 全量校验后签发 | AuditRecorder | 单次 append | 经 commit/witness | 封闭（P21/P27） | action_gate |
| E-04 | **`ProtectedAppendPermit::explicit`** | **pub** | **任意 release 依赖方** | 三类皆可 | **无（调用方字符串）** | **自供非空字符串** | **仅类别+非空** | 调用方 | 直接 append_protected | 可继续进入 commit | **开放 = GAP-1** | P28 负例（新增） |
| E-05 | `AuditStream::append` | pub | 全部读模型/投影 | 通用类别 | 无 permit | 无 | 受保护类别 TBV-018 拒绝 | AuditStream | head CAS+幂等 | 通用 commit | 封闭（P27） | audit_stream |
| E-06 | `AuditStream::append_protected` | pub | E-01/02/03/04 | 受保护类别 | 随 permit | permit 类别匹配 | 类别相等校验 | AuditStream | head CAS+幂等 | 可达 commit | 随 E-04 开放 | repair_identity |
| E-07 | `TestCommitAuthority::commit_in_model` | pub | 测试/af-spec runner | 通用+受保护 | staged 标记 | 无 permit | 受保护仅 parser（编码） | TestCommitAuthority | facts Vec | 直接产 ModelCommitFact | **GAP-2（编码≠绑定）** | canonical_precommit |
| E-08 | `TestCommitAuthority::commit_authorization_record` | pub | 受保护专用提交 | 受保护类别 | VerifiedPreCommitRecord | 随 verified 对象 | 仅 key 字符串比对，未绑定 stream/seq/活记录材料 | TestCommitAuthority | facts Vec | 专用事实入口 | 部分开放（跨记录重用） | P28 负例（新增） |
| E-09 | `VerifiedPreCommitRecord::verify` | pub | 受保护提交前 | 受保护类别 | PreCommitActionBinding | canonical identity | commitment 重算一致；**无目标 stream/seq** | 无状态（密封值） | 不突变 | 作为 E-08 输入 | 跨记录重用缺口 | canonical_precommit |
| E-10 | `issue_bound_test_witness` | pub | witness 签发 | 受保护类别 | commit fact + binding | 无 permit | verify_committed_binding + parser（第二道） | TestCommitAuthority | witness Vec | 事实之后 | 封闭（P26 第二层） | commitment_enforcement |
| E-11 | `RepairTransactionLedger::commit` | pub | coordinator/扁平入口 | AUDIT_BACKFILL | source handle + proof | E-01 | 身份/指纹/proof 索引 | RepairTransactionLedger | 单次 swap | committed fact | 封闭（P27） | repair_identity |
| E-12 | `execute_repair_authorized`（扁平） | pub | 兼容入口 | AUDIT_BACKFILL | 同 E-11 | E-01 | 委托 ledger | 借用 ledger | 同 E-11 | 同 E-11 | 封闭（P27 委托） | repair_path_closure |
| E-13 | 遗留 `execute_repair`/`append_correction`/`issue_proof` | pub | 历史兼容 | repair/correction | 永久错误 shim | 无 | SAV-010/CPC-012/AEV-008 | 无 | 不突变 | 不可达 | 封闭 | repair_retention |

## 2. GAP-1 可执行反例（闭包前事实）

```rust
// release 依赖方视角（无需任何 proof/registry/operation）：
let permit = ProtectedAppendPermit::explicit("AUDIT_BACKFILL", "attacker-string")?;
stream.append_protected(None, "attacker", backfill_core, &permit)?; // 成功
```

判定问题的答案（§2.1）：
- visibility：`pub`，普通 release 依赖方可调用；无 `cfg(test)`/feature 约束；
- 校验内容：仅 `is_protected_category` 与非空字符串；
- 未绑定：Proof、Operation、Stream、Head、Record Identity、Authority Revision、Fence；
- permit 可 Clone、可重复使用、可在任意 stream 使用、与权威撤销无关。

## 3. GAP-2 可执行反例（闭包前事实）

格式合法 V2 key（`bound-v2:append-A:<64hex>`）但摘要由 Binding B 计算、提交记录声明 Binding A：
- E-07 `commit_in_model`：parser 成功即创建 ModelCommitFact（无 binding 重算）；
- E-09 verified 对象不携带目标 stream/seq，同一对象可用于不同记录（跨记录重用）；
- E-08 只比较 `audit_append_identity == record.core.idempotency_key`，不重算活记录 commitment、不校验 evidence/narrative/record_type 全材料。

## 4. 闭包原则（P28 设计约束）

1. 不新建平行权限系统：复用 `ProtectedAppendPermit`、`VerifiedPreCommitRecord`、`VerifiedAuthoritySnapshotHandle`、`RepairTransactionLedger`；
2. permit 改为**操作绑定密封值**，三类操作各自的 issuer 路径唯一；测试构造必须经 P27 registry handle（TEST_ONLY 可溯源），字符串自授权关闭；
3. 受保护 Model Commit 仅保留**一个**完整绑定门；通用 commit 拒绝受保护类别；
4. 通用投影/历史读取/seed 记录继续走通用 append，不破坏 §6.4 General 路径。
