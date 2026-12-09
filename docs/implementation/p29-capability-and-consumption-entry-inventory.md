# P29 Capability and Consumption Entry Inventory（P29-CAPABILITY-AND-CONSUMPTION-ENTRY-INVENTORY）

> 文档编号：AF-P29-ENTRY-INVENTORY@1，日期：2026-11-09
> 方法：先审计后修改；仅依据源码与可执行反例（临时探针 `tests/zz_p29_audit_probe.rs`，闭包后删除）。无 UNVERIFIED 入口默认为安全。
> 纪律：INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN，RELEASE_BLOCKED。

## 0. 诊断前缀登记

规范 §11 建议 `OCV-001..032`。仓库审计发现 **OCV 已被占用**：`crates/af-spec/src/runtime_oracle.rs` 的 `OracleValidationError` 已使用 OCV-001..008（field-closure 门禁，`tests/field_closure.rs` 断言 OCV-005）。按 §11 明文规则「若已占用，应采用新的唯一前缀并登记，不覆盖旧码」，P29 新族登记为：

- **PCV = Permit/Capability Consumption Violation，PCV-001..032**；全仓 grep 确认 PCV 零占用。
- OCV 旧码全部保留、不重编号、不改语义。

## 1. 审计结论摘要（缺口均经可执行反例证实）

| 缺口 | 真实性 | 可执行证据 |
|---|---|---|
| GAP-1：消费端不校验 Operation Identity（同 category/stream、异 operation 成功） | **真实 P0** | `gap_ob01_same_category_same_stream_different_operation_succeeds`：`append_protected` 仅比对 `permit.category()` 与 stream 身份（`stream.rs:572-597`），`binding.operation_id` 无任何消费点比较 |
| GAP-2：Permit 无单一消费约束（Clone 后可驱动多条异材料记录） | **真实 P0** | 同一测试内同一 permit 第二次 append 成功，stream len=2；无 consumption ledger |
| GAP-3：TEST_ONLY permit 消费时不做活权威校验（registry 推进后旧 revision permit 仍被接受） | **真实 P0** | `gap_stale_revision_permit_still_consumed`：publish revision 2 后，绑定 revision 1 的 permit append 成功；`for_test_with_handle` 只把 handle 当见证（`stream.rs:354` 一次 `source_revision()` 读取），不绑定 registry |
| GAP-4：同一 `VerifiedCommitTarget` 可产生多个冲突 Commit Fact | **真实 P1** | `gap_same_commit_target_produces_multiple_facts`：同一 target/request 两次 `commit_authorization_record` 生成 generation 不同的两个 fact（`witness.rs:389-413` 无条件 push，无幂等索引） |
| GAP-5：Commit Fact 无 Capability Domain 标记 | **真实 P1** | `ModelCommitFact`（`witness.rs:99-112`）无 provenance/domain 字段；TestOnlyHandle 与 AuthorityIssued 路径产出的事实在类型上不可区分；`commit_authorization_record` 不接收 permit |
| GAP-6：Target 不绑定 Authority Revision / Transaction Identity，提交时不重验活记录指纹 | **真实 P1** | `commit_binding.rs:47-53` 仅五字段；`commit_authorization_record` 信任 target 对象，无 commit-time revalidation |

### 1.1 §2.1 可达性八问的答案

1. 普通 Release 依赖方能否构造测试 Registry？**能**。`TestAuthoritySourceRegistry::new/publish/issue_handle` 全部 `pub`，无 `cfg(test)`/feature 限制。
2. 能否自发 Active Grant？**能**。`AuthorityObject`/`AuthoritySnapshot` 为公开类型，publish 取得 revision 1。
3. 能否取得 Verified Handle？**能**。`issue_handle(None)` 成功。
4. 能否取得 TestOnlyHandle Permit？**能**。`for_test_with_handle` 公开，永久标记 `TestOnlyHandle`。
5. 能否在 Release 库中执行受保护 Append？**能**。`append_protected` 公开（GAP-1/2/3 即在此面）。
6. 成功结果属于哪个权限域？**当前无域标记**（GAP-5）；事实层面与 AuthorityIssued 不可区分。
7. 是否可能被作为 AuthorityIssued 事实使用？下游提升被结构性阻断：`ProductionAuthorityRoot` 无变体（TBV-007）、`verify_witness` 对 `ExecutionEnvironment::Production` 拒绝、`production_durable_witness` 恒 PBV-013、无 ProductionDurableCommitVerified 构造器。但阻断是隐式的，无端到端 domain 保留。
8. 是否存在 Clone/重放/Feature/类型转换提升路径？Clone 保留 TestOnlyHandle 标记（无提升）；无 feature 门控工厂；但重放无消费账本（GAP-2）、旧 revision 不失效（GAP-3）。

**裁定**：测试模型在 Release 中可运行本身不构成生产权限漏洞（§2.1 注意条款）；真实缺口是 (a) 消费端缺操作级强制语义，(b) domain 未端到端显式化，(c) target/fact 缺新鲜度与幂等。P29 采用规范 §3.4 **方案 A+C 组合**：保留公开测试工厂，强化运行时权限域并降级其授权意义。

## 2. 逐入口矩阵（§2.4 十四列）

| entry | symbol | visibility | caller | capability_domain | authority_source | issuer | operation_identity | record_identity | state_owner | consumption_check | commit_boundary | release_reachability | bypass_status | test_reference |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| E-01 | `ProtectedAppendPermit::for_repair` | pub(crate) | RepairTransactionLedger | AuthorityIssued | RepairAuthorityProof | ledger 内 issuer | proof.context.operation | backfill key | ledger | 签发时绑定，消费点仅 category/stream | ledger swap | 不可达 | 封闭 | repair_identity |
| E-02 | `ProtectedAppendPermit::for_correction` | pub(crate) | append_correction_authorized | AuthorityIssued | CorrectionAuthority | correction issuer | authority.operation | correction key | AuditStream | 同上 | 单次 append | 不可达 | 封闭 | repair_retention |
| E-03 | `ProtectedAppendPermit::for_pre_action` | pub(crate) | AuditRecorder | AuthorityIssued | ActionAdmissionPermit | recorder issuer | action_id | pre-action key | AuditRecorder | 同上 | 单次 append | 不可达 | 封闭 | action_gate |
| E-04 | `ProtectedAppendPermit::for_test_with_handle` | **pub** | 任意依赖方 | TestOnlyHandle | TEST_ONLY registry handle | 调用方+handle | 调用方字符串 | 调用方字符串 | 调用方 | handle 仅作见证（GAP-3） | 无 | **完全可达** | 域标记保留但不被消费点读取 | protected_permit |
| E-05 | `AuditStream::append` | pub | 投影/通用写入 | n/a | 无 permit | n/a | n/a | idempotency key | AuditStream | 受保护类别 TBV-018 | head CAS | 可达 | 封闭 | audit_stream |
| E-06 | `AuditStream::append_protected` | pub | E-01/02/03/04 | 随 permit | 随 permit | n/a | **不校验（GAP-1）** | 仅幂等指纹 | AuditStream | category+stream 两项 | head CAS+幂等 | 可达 | **GAP-1/2/3** | zz_p29_audit_probe |
| E-07 | `TestAuthoritySourceRegistry` | pub | 测试/repair ledger | TEST_ONLY model | 自发布 snapshot | registry | n/a | revision 单调 | registry | resolve_current 校验 foreign/stale（TBV-005/006） | n/a | 可达 | 仅在被 resolve 时权威 | trusted_authority |
| E-08 | `VerifiedCommitTarget::verify` | pub | 受保护提交前 | 随调用路径 | PreCommitActionBinding | n/a | 不适用 | seq+record 指纹 | 无状态值 | 活记录存在/指纹（P28） | 生产 target | 可达 | 无 revision/事务绑定（GAP-6） | full_binding_commit |
| E-09 | `TestCommitAuthority::commit_in_model` | pub | 通用提交 | 通用 | staged | n/a | n/a | append identity | commit authority | 受保护类别 PAV-023 拒绝 | facts Vec | 可达 | 封闭（P28） | full_binding_commit |
| E-10 | `TestCommitAuthority::commit_authorization_record` | pub | 受保护提交 | **无域标记（GAP-5）** | target | n/a | n/a | target.record_key | commit authority | 信任 target，不重验（GAP-6） | facts Vec 无条件 push（GAP-4） | 可达 | **GAP-4/5/6** | zz_p29_audit_probe |
| E-11 | `issue_test_witness` / `issue_bound_test_witness` | pub | witness 签发 | TEST_ONLY 固定 marker | commit fact+binding | commit authority | action 绑定 | fact generation | commit authority | fact 存在性+context 十三查 | witness Vec | 可达 | Production 环境拒绝（结构性） | commit_witness |
| E-12 | `RepairTransactionLedger::commit` | pub | coordinator/扁平 | AuthorityIssued | source+handle+proof | E-01 | 事务身份+proof 索引 | backfill key | ledger 聚合 | proof 单用途+身份冲突索引 | 单 swap | 可达（模型内） | 封闭（P27） | repair_identity |
| E-13 | `append_correction_authorized` | pub | correction 路径 | AuthorityIssued | CorrectionAuthority | E-02 | operation 常量 | target seq | AuditStream | stream/seq/evidence 三比对（PBV-017） | 单次 append | 可达 | 消费点未复核 revision | repair_retention |
| E-14 | `AuditRecorder::pre_action_durable_permitted` | pub | pre-action 路径 | AuthorityIssued | admission permit | E-03 | action_id 相等 | idempotency key | recorder | action+policy+crash 点 | action counter | 可达 | run/epoch 未在 append 点复核 | recorder_gate |
| E-15 | `TestCommitAuthority::verify_witness`（Production 分支） | pub | 生产门尝试 | 生产门 | n/a | n/a | n/a | n/a | commit authority | environment==Production 即拒 | 无 fact | 可达 | 提升阻断（结构） | commit_witness |
| E-16 | `ProductionAuthorityRoot::claim` | pub | 生产根尝试 | n/a | 无构造器 | n/a | n/a | n/a | 无 | 恒 TBV-007 | 无 | 可达 | 不可表示 | trusted_authority |
| E-17 | 遗留 shim（execute_repair/append_correction/issue_proof 旧签名） | pub | 历史兼容 | n/a | 永久错误 | n/a | n/a | n/a | 无 | SAV-010/CPC-012/AEV-008 | 无突变 | 可达 | 封闭 | repair_retention |

## 3. 消费端绑定字段逐项核实（§2.2）

| 绑定字段 | 签发时保存 | 消费点复核位置 | 结论 |
|---|---|---|---|
| Operation Identity | `ProtectedOperationBinding.operation_id` | **无** | GAP-1，PCV-013..015 闭包 |
| Authority Source | registry identity（仅 test handle 路径） | 仅 repair ledger 的 `resolve_current`；`append_protected` 无 | GAP-3 |
| Proof Identity | `authority_reference` | repair `prepare_borrowed` 比对 evidence；独立 append 无 | 内部路径有，公共面无 |
| Authority Revision | `authority_revision: u64` | **无消费点比较** | GAP-3，PCV-019 闭包 |
| Stream Identity | `stream_identity` | `append_protected` PAV-010 检查 | 已封闭 |
| Record Category | `operation.category()` | `append_protected` PAV-008 检查 | 已封闭 |
| Record Material | 无字段 | 仅幂等指纹（同 key 异材料拒绝；异 key 无约束） | PCV-016 闭包 |
| Expected Head/Seq | 无 permit 字段 | `append_inner` head CAS（调用方提供） | 保留 CAS，新增请求级绑定 |
| Run/Epoch | 无 permit 字段 | witness 侧有；append 侧无 | PCV-020（pre-action 上下文） |
| Owner/Fence | store authority 独立平面 | mandatory gate 平面 | 保持独立平面，不合并 |

## 4. Commit Target 审计（§2.3）

- Target 创建后记录可否变化：stream 记录 append-only 不可变，但 **clone 的 stream 可含不同内容**，target 不 pin 活对象版本；
- Stream Head/Seq 推进：target 不捕获 head，后续 append 不使旧 target 失效；
- Authority Revision 变化：target 无 revision 字段（GAP-6）；
- 跨事务复用：target 无 transaction identity；同 target 两次提交成功（GAP-4 反例）；
- 旧 Snapshot 比较：target 根本不接触 snapshot；
- Fingerprint 覆盖：record_type + evidence identities + narrative + idempotency（四材料），未含 envelope/head；
- 重复 Commit Fact：当前允许产生多个 generation（反例证实）。

## 5. 闭包设计原则（P29 约束）

1. 不新建平行权限系统：复用 `ProtectedAppendPermit`、`TestAuthoritySourceRegistry`、`VerifiedCommitTarget`、`RepairTransactionLedger`，新增类型只做**消费语义与域标记**；
2. 新增 `ProtectedCapabilityDomain`（密封枚举）+ `VerifiedPermitDomain`（密封验证值）+ `TestModelAuthorityBoundary`（测试模型所有者边界），domain 只能由 permit provenance 经受控验证产生，调用方不能自报；
3. 新增 `ProtectedAppendRequest` / `ProtectedOperationContext` / `VerifiedOperationConsumption` 与 `PermitConsumptionLedger`：消费端逐项重比 operation/proof/revision/stream/category/材料/head，TEST_ONLY permit 强制活 registry 解析；
4. `VerifiedCommitTarget` 增加 revision/事务/head 绑定与 `revalidate`；`commit_authorization_record` 增加幂等索引与 domain 入参，重复请求返回同一 fact 或冲突拒绝；
5. 通用 append、primary evidence projection、seed/other 测试记录路径不回归（§6.4）；
6. 全部为内存模型；durable/跨进程/生产 ACK 保持 BLOCKED。
