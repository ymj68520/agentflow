# Runtime Plan/Journal Registration Request — Review-Only Material (P12)

> **文档编号**：AF-REGISTRATION-REQUEST-P12@1
> **日期**：2026-11-05
> **性质**：**审查材料，不是注册结果**。无 SpecificationId/RuleId/ABI 编号被分配，
> 无 registry/staging/golden 写入。机器投影：
> `docs/implementation/drafts/runtime-plan-journal/registration-request.draft.json`
> （schema `agentflow.internal.runtime-registration-request/1-draft`）。
> 两个候选家族仍是提案 ID：`agentflow.runtime.plan@1`、`agentflow.runtime.journal@1`。

## 1. 候选家族与待注册对象

| 家族 | Object/Record/Variant | 编号种类 | 实测数量（代码重算） |
|---|---|---|---|
| runtime.journal@1 | JournalEventEnvelope record | field_no | 15 |
| runtime.journal@1 | 22 payload variants | variant_case | 22 |
| runtime.journal@1 | payload record 字段（39 参考字段，跨 17 个带字段事件） | field_no | 39 |
| **journal 合计** | | | **76**（与 P11 基线一致，RRV-002 守卫） |
| runtime.plan@1 | 9 个草案合同记录（PlanCore/digest/LockGraph/digest/version/closure/obligation/inputs/publication） | record | 9 |

## 2. 已有正式 ABI 复用分析

复用仅在 AFIDL1 13 个机器原语封闭清单内主张（`REUSABLE_AFIDL_PRIMITIVES`）：

- 可复用：bool（proceed/satisfied/ready/closed）、uint32/uint64（attempt/ordinal/iteration/seq/version）、
  string（全部标识符字段）、option（logical_time/causation/output 等）、list（闭包/集合字段）、
  bytes（32 字节 digest 字段）。
- 不可复用、必须新建 record/variant：`ComputationOccurrence` 键、TerminalOutcome 四值枚举、
  EffectReceiptState 四值枚举、22 payload variant 本身、DigestRef 语义类型、
  RuntimeObligationTemplate、LockGraph edge record。
- 复用主张无 basis 即 RRV-004；`reusable_type_basis` 对复合类型返回 None。

## 3. 仍缺语义定义的字段（不可在本轮编号）

- logical_time / committed_at：证据 UNSPECIFIED，规范时间语义完全未决（字段保留不删除）。
- payload_digest / dedupe_digest / integrity：内部裸 SHA-256，canonical ACE1 bytes 与
  HashV1 inclusion 未冻结；dedupe 无对应已登记 domain。
- 39 个 payload 参考字段的 wire 类型/基数/失败词汇（TaskAttemptOutcome.failure 开放）。
- MigrationApplied payload（2 个缺失字段，schema_status=MISSING）。
- source/target/causation 身份词汇；event_id 派生算法；Run/Epoch wire 绑定。

## 4. 影响的冻结制品与授权链

| 制品 | 影响预测 | 所需授权 |
|---|---|---|
| `spec/registry/{specifications,rules,abi-numbers}.json` | 两家族 + 76/9 编号 + 新 rule（若建 RUNTIME area） | AFIDL_NUMBERING |
| Analysis8 八个 g01 staging | 新 area/rule 触发 analysis8 摘要失配（C-4 已实证 compiler identity 降级） | STAGING_REMATERIALIZATION |
| portable-root-export-revalidation golden | 与 staging 同批再生成 | 同批授权，禁止单独刷新 |
| `spec/conformance/opcode/runtime-golden.json` | runtime oracle 冻结前置（当前全 draft_blocked） | GOLDEN_FREEZE（独立 oracle 建成后） |
| CompatibilityManifest/Upcaster（不存在，TODO-ARTIFACT-006） | internal_sha2→HashV1（12 对象）、/0-draft→@1、NAMING-1 alias 入 wire 均需 Edge | 独立发布授权 |

## 5. 建议安全执行顺序与不可逆风险

1. 先冻结 canonical bytes（plan/journal payload 的 ACE1 布局）与独立 oracle——**无 golden 不编号**。
2. AFIDL_NUMBERING 授权下产出两家族 AFIDL（76/9 编号），复用第 2 节原语映射。
3. 同一授权批次完成 Analysis8 staging + portable golden 重物化以解除 C-4，再注册 rule。
4. 版本化迁移（Upcaster）与内部 digest 切换最后执行；digest 算法/字段 inclusion 变更属
   §7.1 九类语义 breaking，无 Upcaster 前不可逆。
5. 回退边界：草案与投影文件可独立回退；一旦编号进入 ABI registry 即受 number 永不复用约束，
   回退只能走 retired 状态而非删除。

## 6. 前置工件（PREREQUISITE_ARTIFACTS，当前全部未满足）

field-level AFIDL 模块（未编写）、独立 runtime oracle golden 冻结、
CompatibilityManifest/Upcaster、C-4 staging 重物化授权、portable golden 再生成授权。
`validate_prerequisites`（RRV-001..006）在当前状态下零错误仅说明审查守卫本身有效，
不代表任何前置已满足；所有 demand 行 `numbering_ready=false`。
