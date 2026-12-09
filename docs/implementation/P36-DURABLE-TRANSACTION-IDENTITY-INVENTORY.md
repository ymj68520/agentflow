# P36-DURABLE-TRANSACTION-IDENTITY-INVENTORY

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN / freeze=BLOCKED
> 对应 AF-PHASE-P36-EXECUTION@1 §3.4；每个条目按 §3.4 的 14 字段合同记录。
> 所有 `actual_test` 均可在仓库内重新执行；证据级别词汇见 §18.3。

## 0. tk09/tk10 复核结论（§3 前置审计）

P35 的 `tests/p35_takeover_recovery.rs::tk09/tk10` 是本阶段的触发现象：

| 现象 | 物理事实 | 逻辑事实 | 裁定 |
|---|---|---|---|
| tk09：同一 `tx-same` + 同一空状态提交两次 | 生成 gen-1、gen-2 两个快照文件 | 两次载荷字节完全相同，零新增 record/permit | **Case A（物理重写非逻辑重复）**：文件存储无去重合同，仅证明物理可重写 |
| tk10：同一 `tx-shared` + 不同 stream label | 生成 gen-2 | 第二次材料摘要不同 | **Case B（潜在冲突被无合同接受）**：V0 头只存最近一个 tx 身份，无法证明也无法拒绝冲突 |

结论（INV-P36-01..03）：物理 generation 不是逻辑事务身份；V0 存储
（`LocalFileTransactionStorePrototype`）不承担持久去重，其 tk09/tk10 标注
`NO_EXACTLY_ONCE_CLAIM` 保持有效。P36 的 V1 存储对同一身份执行
Absent/Replay/Conflict 三决策，tk09 式重放返回既有提交（DTI-015 防新 generation），
tk10 式异材料重绑定被 DTI-010 拒绝。

## 1. 四层身份分离（INV-P36-01）

1. **Physical Snapshot Generation**：`gen-N.snap` 单调物理版本，V0/V1 各自编号，
   不表达业务事务。
2. **Logical Transaction Identity**：调用方提供的 `transaction_identity`，
   经 DTI-001/002 校验后作为持久索引键。
3. **Protected Fact Identity**：record idempotency key、permit fingerprint、
   operation id 三类受保护事实身份，随索引条目绑定并在恢复时交叉验证。
4. **Commit Receipt Identity**：
   `frame_hash("p36.commit-receipt", store|tx|material|gen|rev)`，
   重放返回原始回执身份，不签发新回执。

## 2. 14 字段条目清单

字段顺序：entry_symbol / transaction_identity_source / material_digest_source /
physical_generation / logical_commit_identity / previous_commit_lookup /
duplicate_decision / conflict_decision / persistent_index_owner / commit_boundary /
recovery_source / actual_test / evidence_level / disposition。

### 2.1 `LocalFileTransactionStorePrototype::commit_with_kernel_guard`（V0，P35）

- **transaction_identity_source**：入参字符串，仅写入快照头，不建索引。
- **material_digest_source**：`frame_hash("p33.local-durable.payload", encode_payload)`。
- **physical_generation**：内存计数 +1 后落盘。
- **logical_commit_identity**：无；同身份重放不可证明。
- **previous_commit_lookup**：无。
- **duplicate_decision**：无合同（tk09 允许物理重写）。
- **conflict_decision**：无合同（tk10 异材料被接受）。
- **persistent_index_owner**：无。
- **commit_boundary**：temp→rename→dir-sync→pointer→dir-sync（V0 序列）。
- **recovery_source**：`LocalRecoveryVerdict` + V0 快照。
- **actual_test**：`p35_takeover_recovery::tk09/tk10`、`p36_snapshot_integrity::integrity_v0_fixture...`。
- **evidence_level**：LOCAL_FILE_IO_OBSERVED。
- **disposition**：保留为遗留 V0 路径，P36 不修改其语义。

### 2.2 `LocalDurableSnapshotV0`（AFP33LS0）

- 字段合同见 `durable/snapshot.rs`；只含最近事务身份与完整 payload，
  无索引帧；V1 存储遇到 V0 头返回 `LegacyV0WithoutIndex`（DTI-039/040）。
- **actual_test**：`ti15_v0_head_is_legacy...`、`integrity_v0_fixture...`。
- **evidence_level**：LOCAL_FILE_IO_OBSERVED；**disposition**：只读保留，禁止隐式迁移。

### 2.3 `ProtectedAppendState::commit`（内存聚合，P30/P31）

- **transaction_identity_source**：append identity（record idempotency key）。
- **material_digest_source**：record material fingerprint。
- **duplicate_decision**：同 append 身份返回既有消费（TIV 族）。
- **conflict_decision**：`PermitReuseAcrossTransaction`（TIV），持久层由 DTI-012 二次执法。
- **persistent_index_owner**：无（易失）；恢复后由 V1 payload 重建。
- **actual_test**：`tests/protected_transaction.rs`、`tests/operation_consumption.rs`。
- **evidence_level**：IN_MEMORY_RUNTIME_VERIFIED。
- **disposition**：作为 V1 payload 的事实来源继续使用。

### 2.4 `PermitConsumptionLedger`

- 持有 permit 单次使用与 append 幂等索引；其事实被
  `LocalStatePayload.consumed` 完整持久化，V1 索引的 permit 列表与之一致（DTI-014）。
- **actual_test**：`tx_index::dangling_permit_reference_is_dti_014`。
- **evidence_level**：STRUCTURAL_VERIFIED（持久交叉验证）。

### 2.5 Append Idempotency Index（内存）

- 易失索引，进程重启后从 payload 重建；P36 不把它当作持久事实来源。
- **disposition**：与持久 `DurableTransactionIndex` 分层，禁止混用声称。

### 2.6 `LocalRecoveryVerdict`（V0 恢复词汇）

- Committed/PreparedOnly/Corrupted 等七态；不包含事务历史查询能力。
- **actual_test**：`ar01/ar02`。**evidence_level**：LOCAL_FILE_IO_OBSERVED。

### 2.7 `commit_ack_case_expectation`（P34/P35 分类助手）

- 崩溃/Ack 分类规则；P36 的 AR 系列延续“缺 ACK 不等于 NOT_APPLIED”。
- **actual_test**：`p36_ack_recovery::ar01..ar12`。

### 2.8 tk09 / tk10

- 见 §0；**disposition**：作为 P36 合同的反例基线保留，断言不修改。

### 2.9 `DurableTransactionIndex`（P36 新增，`durable/tx_index.rs`）

- **transaction_identity_source**：仅 V1 提交路径可注册的键。
- **material_digest_source**：与 V0 同标签同载荷的摘要（共用 `PAYLOAD_DIGEST_TAG`）。
- **previous_commit_lookup**：`lookup(tx, material)` 三决策。
- **duplicate_decision**：Replay 返回既有条目，零新事实（DTI-011/015 防护）。
- **conflict_decision**：Conflict → DTI-010；跨事务 permit → DTI-012。
- **persistent_index_owner**：索引自身，嵌入 V1 快照同字节块发布。
- **commit_boundary**：与快照原子同发布，无独立文件、无独立时间窗。
- **recovery_source**：`verify_against_payload` 交叉验证 + 索引摘要重算。
- **actual_test**：`tx_index` 单元测试 7 项、`ti02/ti03/ti12_13`。
- **evidence_level**：LOCAL_TRANSACTION_REPLAY_VERIFIED / STRUCTURAL_VERIFIED。
- **disposition**：P36 唯一持久事务事实来源。

### 2.10 `LocalDurableSnapshotV1`（AFP36LS1）

- V0 同序头 + payload + 索引摘要 + 索引帧；magic/version 独立识别，
  尾字节或摘要篡改即 DTI-033  Corrupted。
- **actual_test**：`v1_roundtrip...`、`foreign_store_magic...`、`ar08_09`。
- **evidence_level**：LOCAL_FILE_IO_OBSERVED。

### 2.11 `LocalDurableTransactionStore::commit_idempotent_with_kernel_guard`

- **previous_commit_lookup**：锁内 `read_pointer` + V1 头加载 + 索引查询。
- **duplicate_decision**：Replay 直接返回，不进入发布序列。
- **conflict_decision**：DTI-010；authority 漂移同判（TI-07）。
- **commit_boundary**：第二次锁内指针读 + guard 身份再校验后才 rename。
- **recovery_source**：`DurableRecoveryVerdict` 五态 + `DurableTransactionQuery`。
- **actual_test**：TI/DH/AR 全部 48 个集成测试 + Gate R-01..R-17。
- **evidence_level**：LOCAL_DISK_HEAD_CAS_VERIFIED /
  LOCAL_CROSS_PROCESS_REVALIDATION_VERIFIED。

### 2.12 `DurableTransactionQuery`

- Found(entry) / HistoryUnknown；UNKNOWN 是显式证据态，绝不推断 NOT_APPLIED
  （DTI-025）。**actual_test**：`ti16`、`ar12`、`px06`。

### 2.13 `p36-tx-child`（独立进程子进程）

- 独立打开/恢复/提交/查询，行输出 `P36_*` 协议；用于 46 个跨进程 oracle 案例。
- **actual_test**：`p36_process_stale_state::px01..px08`、oracle F/D/E 进程组。
- **evidence_level**：LOCAL_CROSS_PROCESS_REVALIDATION_VERIFIED；SIGKILL 场景
  标注 RUNTIME_TERMINATION，非断电证据（DTI-046）。

### 2.14 `verify_against_payload` / recovery lineage

- 索引条目对 record/permit/gen/rev 的四类交叉验证，输出 DTI-013/014/016/038；
- **actual_test**：`dangling_record/permit_reference_is_dti_013/014`、
  `entry_beyond_head_generation_is_dti_038`、`integrity_pointer_rollback...`。
- **evidence_level**：STRUCTURAL_VERIFIED + 损坏注入 FILE_IO 观察。

## 3. 禁止推断（§6.3）

`ACK_MISSING => NOT_APPLIED`、`POINTER_EXISTS => VALID_TRANSACTION`、
`LOCK_RELEASED => SAFE_TO_RETRY`、`GENERATION_ADVANCED => NEW_BUSINESS_TRANSACTION`、
`AUDIT_COMMITTED => WITNESS_ISSUED`、`LOCAL_TRANSACTION_IDEMPOTENT => EXTERNAL_EOS`
六条推断在 V1 代码路径中均无对应分支；Gate 28 决定性字段与 184-case oracle
维持这些禁止项的机器证据。
