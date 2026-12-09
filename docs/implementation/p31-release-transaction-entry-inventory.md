# P31-RELEASE-TRANSACTION-ENTRY-INVENTORY@1

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 阶段：P31 Release-reachable Transaction Closure　状态：P31_PARTIAL_BLOCKED（见末尾裁定）

本清单回答 AF-PHASE-P31-CONTINUATION@1 §2：列出所有仍能成功创建受保护 Audit
Record 的 Release 可达入口，并对每个入口裁定其正式状态发布语义。证据级别为
MODEL_VERIFIED（单进程、内存内确定性模型）；生产/崩溃/分布式结论一律 BLOCKED。

## 1. 判定口径

- **SINGLE_SWAP_MODEL_VERIFIED**：一次 `self.clone()` + 一次聚合赋值发布全部平面。
- **RESTRICTED_SUCCESS_PARTIAL**：仍可成功创建受保护事实，但发布到调用方两个独立
  所有者；仅证明 `Result::Err` 故障模型下的原子性，panic/unwind 显式 UNVERIFIED。
- **NOT_RELEASE_REACHABLE**：`pub(crate)` 或 `#[cfg(test)]`，外部 crate 不可达。
- 全 crate 无 `impl Drop`、无 `catch_unwind`、无 panic hook（grep 证据），因此
  panic 窗口没有静态证明，也没有被错误地标记为已闭合。

## 2. 入口清单（每条含符号、可见性、是否能成功写入受保护记录、发布点、处置）

| # | 符号（file） | 可见性 | 可成功写受保护记录？ | 正式发布点 | 处置 |
|---|---|---|---|---|---|
| 1 | `ProtectedAppendState::commit`（protected_transaction.rs） | pub | 是（主边界） | 一次 `*state = ProtectedAppendState{..}` | SINGLE_SWAP_MODEL_VERIFIED |
| 2 | `ProtectedAppendTransactionCoordinator::commit` | pub | 是 | 委托 #1 的单次聚合交换 | SINGLE_SWAP_MODEL_VERIFIED |
| 3 | `PermitConsumptionLedger::consume_and_append`（consumption.rs） | pub | 是（无需聚合实例） | 临时聚合单交换后回写两个外部 `&mut` | RESTRICTED_SUCCESS_PARTIAL |
| 4 | `AuditRecorder::pre_action_durable_permitted`（recorder.rs） | pub | 是 | 经 #3 回写；随后 recorder 自身 witness/counter 为独立平面 | RESTRICTED_SUCCESS_PARTIAL |
| 5 | `repair::append_correction_authorized`（repair.rs） | pub 自由函数 | 是 | 经 #3 回写两个 `&mut` | RESTRICTED_SUCCESS_PARTIAL |
| 6 | `publish_protected_append`（protected_transaction.rs） | pub(crate) | 是（crate 内） | 兼容薄层：克隆→临时聚合→单交换→无故障回拆 | RESTRICTED_SUCCESS_PARTIAL / NOT RELEASE VISIBLE |
| 7 | `legacy_consume_and_append` | pub(crate) | 是（crate 内） | 同 #6 | NOT_RELEASE_REACHABLE |
| 8 | `run_protected_append` | pub(crate) | 是（crate 内，聚合驱动） | 一次聚合交换 | NOT_RELEASE_REACHABLE（引擎） |
| 9 | `AuditStream::append_protected`（stream.rs） | pub(crate) | 机制上可以，但所有调用点都作用于克隆候选 | 候选上的变更，聚合交换前不可观察 | NOT_RELEASE_REACHABLE |
| 10 | `AuditStream::append`（通用入口） | pub | 否：受保护类别前置拒绝 | — | TBV-018 拒绝 |
| 11 | `RepairTransactionLedger::commit`（repair_transaction.rs） | pub | 是（修复聚合，独立平面） | 一次 `*self = candidate` | SINGLE_SWAP_MODEL_VERIFIED |
| 12 | `TestCommitAuthority::commit_authorization_record`（witness.rs） | pub | 是（受保护 commit fact） | 一次 `self.working = candidate`（六字段工作集） | SINGLE_SWAP_MODEL_VERIFIED |
| 13 | `TestCommitAuthority::issue_test_witness` | pub | 仅签发见证，不写审计流 | 无审计发布；受保护事实受统一守卫 PBV-022 | WITNESS_GUARDED |
| 14 | `TestCommitAuthority::issue_protected_test_witness` | pub | 仅签发见证 | 无审计发布；domain 缺失 TIV-013 | WITNESS_GUARDED |
| 15 | `issue_bound_test_witness` | pub | 仅签发见证 | 委托 #13 | WITNESS_GUARDED |
| 16 | `production_durable_witness` | pub | 永不成功 | 恒 PBV-013 | PRODUCTION_BLOCKED |
| 17 | `InMemoryTransactionBackend::run`（transaction.rs，D-A 平面） | pub | 不写审计流；独立准入平面 | 一次 `self.working = candidate` | SINGLE_SWAP_MODEL_VERIFIED（独立状态机） |

`unexplained_protected_success_entries = 0`：每个能成功产生受保护事实的入口都已
在表中给出处置，并由第 23 门禁的 `release-entry-surfaces` 投影机器固定。

## 3. 四种情形的验证结果（§2.3）

1. **正常返回**：聚合路径一次交换后 stream/ledger/双索引同时可观察；外部测试
   `release_p31_surface::sp01`、`sp10`、`sp11` 验证。
2. **错误返回**：七个提交前故障阶段全部为严格零变更（`sp02_to_sp05` 遍历
   `TransactionFaultStage` 并断言 `stream_len()==0 && ledger().is_empty()`）。
3. **异常展开（panic/unwind）**：无 `Drop`/`catch_unwind`，两个回拆移动之间的
   panic 安全性**无法在当前所有权模型内证明**，标记 UNVERIFIED，未作闭合声明。
4. **状态可观察性**：聚合路径在交换前只触碰克隆；兼容薄层的回拆发生在聚合已提交
   之后、且回拆本身是无故障、无 fallible 调用的移动。

## 4. 调用方能否绕过 ProtectedAppendState（§2.4）

- 能，以**受限成功**方式：#3/#4/#5 接受两个独立 `&mut`，调用方无需构造
  `ProtectedAppendState` 即可成功写入。但三者都收敛到同一个
  `run_protected_append` 算法（域→单次使用→幂等→完整绑定校验顺序不变），不存在
  第二套校验；绕过的只是“单一聚合所有权”，不是绑定/授权规则。
- 不能绕过的部分：受保护类别无法走通用 `append`（#10）；机械 `append_protected`
  对外部不可见（#9）；密封 permit/revision/witness 无法外部构造（release probe
  85–96 以 E0451/E0603/E0616/E0624 固定）。

## 5. 兼容性迁移与冻结门禁冲突分析（§2.5）

- `consume_and_append`、`pre_action_durable_permitted`、`append_correction_authorized`
  被 P18–P30 冻结 oracle 与投影（符号名字符串内嵌）以及大量测试成功调用。
  若把签名收紧为只接受聚合，或令其不再产生有效受保护事实，会破坏 22 个历史门禁
  与既有合同——这是不可在本阶段单方面做的破坏性变更。
- 因此采用 CONTINUATION §2 允许的第二种处置：**保留兼容接口 + 受限成功语义 +
  机器固定 PARTIAL**。第 23 门禁的校验器把
  `LEGACY_TWO_REF_PUBLICATION_STATUS` 钉为 `RESTRICTED_SUCCESS_PARTIAL`，并在
  `single_publication_fully_closed_across_all_entries=false` 上断言；任何把它改标为
  完整闭合的尝试都会使门禁失败（测试
  `single_publication_discloses_the_legacy_partial_boundary`）。
- 未来迁移路径（需独立授权）：让 recorder/correction 持有 `ProtectedAppendState`
  而非拆分的 stream+ledger，再把双 `&mut` 签名标记 `#[deprecated]` 并在下一阶段
  移除；本阶段不实施，以免破坏冻结合同。

## 6. 外部 API 可达性测试

- `af-audit-runtime/tests/release_p31_surface.rs`（9 测试，仅公共 API）：聚合单次
  发布、提交前零变更、ACK 丢失、幂等/冲突、恢复、兼容入口共享校验、LIV 稳定性、
  持久化过度声明阻断。
- `tools/release-probe`：96 个拒绝编译探针（新增 85–96）证明私有边界对 release
  依赖者不可见，`verify.sh` rc=0。
- af-spec 第 23 门禁 oracle：144/144，其中 16 个 RUNTIME 实测、128 个 STRUCTURAL
  真实类型/常量断言，验证类型逐案标注，不冒充故障注入。

## 7. 阶段裁定

`P31_PARTIAL_BLOCKED`。新聚合主路径满足 INV-P31-01 的单一正式状态发布；但 #3/#4/#5
三个 Release 可达成功入口仍以受限成功方式回写两个外部所有者，其全路径单一发布在
panic/unwind 维度未闭合，故不使用 `P31_COMPLETE_MODEL_VERIFIED`，RELEASE_BLOCKED
不变。
