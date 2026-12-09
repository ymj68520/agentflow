# P32-LEGACY-PROTECTED-API-COMPATIBILITY-INVENTORY@1

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P32-EXECUTION@1 §3.3。约束按 FROZEN_MACHINE_ARTIFACT /
> HISTORICAL_TEST_EXPECTATION / UNFROZEN_RUST_API / NORMATIVE_PUBLIC_CONTRACT
> 四级区分，避免把“旧代码不能改”混为一谈。

## 1. 四级约束的事实结论

- **FROZEN_MACHINE_ARTIFACT**：磁盘上的 oracle JSON、draft projection、
  Portable Golden。它们在 P32 保持字节不变；这些文件**不执行** Rust，因此其中出现的
  symbol 字符串不构成对 Rust 签名的冻结。
- **HISTORICAL_TEST_EXPECTATION**：历史测试对旧 API 成功返回的断言。这些是可迁移的
  Rust 调用点；P32 把调用方改为聚合入口，未修改任何 oracle 的 expected code。
- **UNFROZEN_RUST_API**：内部双 `&mut` 受保护写入入口，属当前授权可收紧范围。
- **NORMATIVE_PUBLIC_CONTRACT**：未找到任何正式批准、要求保留“双所有者受保护成功”
  的不可破坏 API 合同来源。既有先例（`AuditError` 跨族发出 `TBV-018`、PCV 枚举可
  发出 LSV-001）证明跨诊断族的稳定码是被接受的模式。

## 2. 逐入口迁移表

| symbol | current_signature（P31） | current_success_behavior | frozen_reference | normative_status | release_reachability | state_owner（P32 后） | migration_candidate | test_migration_required | historical_artifact_impact | remaining_blocker |
|---|---|---|---|---|---|---|---|---|---|---|
| `PermitConsumptionLedger::consume_and_append` | `(&mut self, &mut AuditStream, …)` | 受保护成功，回写两个外部所有者 | 仅在 projection 字符串与历史测试出现，无字节级 Rust 冻结 | UNFROZEN_RUST_API | pub | 无（拒绝受保护写） | 保留 symbol，受保护写返回 LSV-001；调用方迁移到 `ProtectedAppendState::commit` | 是（8 测试文件 + af-spec 夹具） | 历史 JSON 零改动 | panic/unwind 不在该入口建模（已整体迁移到聚合） |
| `AuditRecorder::pre_action_durable_permitted` | `(&mut self, &mut AuditStream, &PreActionRequest, &permit)` | 经上者受保护成功 | projection 字符串 + 历史测试 | UNFROZEN_RUST_API | pub | 调用方传入的 `ProtectedAppendState` | 签名改为收 `&mut ProtectedAppendState`；recorder 移除自有 ledger | 是（recorder_gate/cross_plane/af-spec） | 历史 JSON 零改动 | recorder 自身 witness/counter 仍是独立平面，不与审计提交混为一谈 |
| `repair::append_correction_authorized` | 自由函数 `(&mut AuditStream, head, candidate, authority, &mut ledger)` | 受保护成功 | projection 字符串 + 历史测试 | UNFROZEN_RUST_API | pub | 调用方传入的 `ProtectedAppendState` | 签名改为收 `&mut ProtectedAppendState`；P28/P29 操作绑定校验顺序不变 | 是（4 测试文件 + af-spec 两 oracle） | 历史 JSON 零改动 | 无新增；修复仍走同一完整绑定校验 |
| `publish_protected_append` / `legacy_consume_and_append` | pub(crate) 兼容薄层 | 临时聚合成交后回拆 | 无外部引用 | UNFROZEN_RUST_API | 不可达 | — | **删除**（消除双所有者回拆路径） | 内部引用清理 | 无 | 已无残留路径 |
| `ProtectedAppendState::commit` | `(&mut self, …, injection)` | 单聚合单交换成功 | P31 引入，P32 成为唯一受保护成功边界 | UNFROZEN_RUST_API（新） | pub | self | 直接作为迁移目标；recorder/correction/夹具全部收敛 | 新增 LM 测试 | 无 | 仅模型原子性，崩溃维度 BLOCKED |

## 3. FROZEN_CONTRACT_CONFLICT 评估

按 §3.4 决策规则逐项核对：历史机器语料只固定 symbol 名称与诊断码，不要求双 `&mut`
入口成功；历史测试可在不改 oracle expected 的前提下迁移调用方（已完成且 23 个历史
门禁保持 EXIT=0）。因此**不存在**需要登记的 `FROZEN_CONTRACT_CONFLICT`，无需因此
保留 PARTIAL。历史合同冲突计数在
`legacy-entry-migration.draft.json` 机器固定为 0。

## 4. 回归影响与验证

- 诊断族零重编号：AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV/LIV/OCV 全保留，
  仅纯新增 LSV-001..040 与 PCV 枚举的跨族 LSV-001 发射；PBV-022 保留。
- 普通（非受保护）`AuditStream::append`、只读 recovery helper、`RepairTransactionLedger`
  单聚合语义均不回归。
- 第 23、24 门禁与全工作区测试全绿（见 p32-logs）。
