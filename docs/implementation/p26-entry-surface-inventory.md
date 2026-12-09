# P26-ENTRY-SURFACE-INVENTORY@1

> **日期**：2026-11-09
> **范围**：freshness、repair、commitment、grant/policy 四类敏感执行入口
> **方法**：源码事实审计（先证明缺口，再实施闭包），每个入口给出可验证处置，无 UNVERIFIED 项
> **纪律**：仅记录 release 可达的受保护状态写入口；模型内 TEST_ONLY 边界显式标注

## 1. Commit Freshness 入口

| 符号 | visibility | 状态所有者 | 权限来源 | P25 缺口 | P26 处置 |
|---|---|---|---|---|---|
| `AdmissionTransactionRequest.freshness` | pub 字段 | 调用方持有 | 无（`Option` 可省略） | `None` 跳过 guard 即可提交 | 改为必填 `&CommitAuthorityExpectation`，类型层面消除 `None` 成功路径（ECV-001） |
| `InMemoryTransactionBackend::run` | pub | 后端 working set | registry + store | 入口一次 `verify_admission`，提交点无重验 | 提交点无条件调用 `CommitAuthorityGuard::check`，失败候选丢弃 |
| `CommitAuthorityGuard::check` | pub 关联函数 | 借用 registry/store/snapshot | 实时读取 | 不检查 grant/policy 对象 | 增加 `AuthoritySnapshot` 参数，校验对象存在性、Active 状态、revision、scope（ECV-007..010） |
| `CommitAuthorityExpectation` | pub 类型，私有字段 | registry 上下文 | `for_context` 密封构造 | grant 来源非强制 | 新增必填 `GrantAuthorityBinding`，无绑定无法构造 |

## 2. Repair 写入口

| 符号 | visibility | 状态所有者 | P25 缺口 | P26 处置 |
|---|---|---|---|---|
| `execute_repair_authorized`（repair_authority） | pub 函数 | 借用 stream + proof registry | 独立执行 `record_use → append`，append 失败留下半事务 | 改为薄包装，委托 `RepairTransactionCoordinator::execute_borrowed`，删除独立写入逻辑（ECV-011） |
| `RepairTransactionCoordinator::execute_borrowed` | `pub(crate)` | 单一事务核心 | 不存在（P25 新增但未被扁平入口复用） | 成为唯一 proof-consume + audit-append 写核心，clone-and-swap 保证失败零变更（ECV-012） |
| `RepairProofUseRegistry::record_use` | pub | proof ledger | 可被外部直接调用制造孤儿消费 | 保留但成功提交路径只经 `execute_borrowed`；单次使用语义不变（ECV-013） |
| `AuditStream::append`（repair 用途） | pub | stream | 任意代码可 append | 非 repair 专属入口保留；repair 成功路径统一走事务核心，head/证据/权威在 prepare 阶段全部前置检查 |
| `RepairTransactionCoordinator::commit` | pub | coordinator 所有权 | 与扁平入口两套逻辑 | 共享同一 prepare/clone-swap 核心，幂等与冲突判定一致 |

## 3. Commitment 生产/见证入口

| 符号 | visibility | P25 缺口 | P26 处置 |
|---|---|---|---|
| `PreCommitActionBinding::bound_idempotency_key` | pub，返回 String | 可产出 parser 拒绝的 key | 保留供历史读取/诊断，文档标注不可用于新授权记录 |
| `bound_record_core` | pub | 直接使用未校验 String key | 保留但降级为兼容构造；新授权记录改用 `bound_record_core_canonical` |
| `bound_record_core_canonical` | P26 新增 pub | 不存在 | 强制 `ValidatedAppendIdentity` + 密封 `CanonicalBoundCommitmentKey`，构造即 round-trip（ECV-016） |
| `ValidatedAppendIdentity::new` | pub，私有内部值 | — | 单一合法域规则，非法输入 FTV-016（runner 映射 ECV-016） |
| `TestCommitAuthority::issue_bound_test_witness` | pub | 接受自洽但非 canonical 的 record key | 增加 `parse_bound_v2_key` 强制门，失败拒绝签发（ECV-019） |
| `verify_committed_binding` | pub | 已拒绝 legacy truncated | 保持，legacy 仍 SAV-018/ECV-017，unknown 版本 ECV-018 |

## 4. Grant / Policy 权威入口

| 符号 | visibility | 权威来源 | P25 缺口 | P26 处置 |
|---|---|---|---|---|
| `AuthoritySnapshot::object` | pub | TEST_ONLY 快照 | guard 不读取 | guard 提交点解析绑定对象，缺失即 ECV-007 |
| `AuthorityObject.state` | pub 枚举 | 快照注册 | 撤销仅存在于故障枚举 | Revoked→ECV-008，Expired→ECV-009 |
| `AuthorityObject.revision / grant_scope` | pub 字段 | 快照注册 | 无提交点比对 | 与 `GrantAuthorityBinding` 逐字段比对，revision 漂移 ECV-002，scope 收窄 ECV-009 |
| `AuthoritySnapshot.revision` | pub | 快照 | 无快照新鲜性检查 | 不匹配绑定 snapshot_revision 即 ECV-010（BLOCKED_MISSING_AUTHORITY_SOURCE） |
| 生产 Policy Authority Store | 不存在 | — | 模型无法观察真实生产权威 | 保持 `BLOCKED_MISSING_AUTHORITY_SOURCE`，不自造生产存储；TEST_ONLY 快照不可提升 |

## 5. 审计结论

- 四个 P0 旁路在 P25 源码中均真实存在，本清单逐项给出关闭后的唯一受控路径；
- 不存在 `UNVERIFIED` 的受保护写入口：模型内写入要么经过强制 guard/事务核心/canonical 门，要么显式标记为历史只读或 TEST_ONLY；
- 跨进程线性化、生产权威存储、durable 恢复仍在授权范围外，对应阻断在 readiness 投影与 ECV-010/023 中保持。
