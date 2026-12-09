# Phase Spec P36 — Durable Transaction Identity, Cross-process Stale-state CAS, Recovery Replay & V0/V1 Compatibility Report

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN /
> freeze_eligibility=BLOCKED / ratified=false / RELEASE_BLOCKED
>
> 授权：AF-PHASE-P36-EXECUTION@1；上游裁定：`P35_LOCAL_KERNEL_WRITER_CLOSURE_VERIFIED`
> 构建纪律：`--locked --offline -j 1`，RUST_TEST_THREADS=2，零 git commit/push/merge，
> HEAD 全程保持 `af141aa3b343c45cb7aad2b68379217f1f523f74`。
> 所有机器数字来自本机实测；非声称字符串（UNVERIFIED/BLOCKED）是治理常量。

## A. Environment / Git

| 项 | 值 |
|---|---|
| git HEAD | `af141aa3b343c45cb7aad2b68379217f1f523f74`（与 P35 终态相同，零提交） |
| branch | `linux/linux-primary-migration` |
| porcelain（-uall 折叠） | 338 路径（P35 终态 334 + P36 新增文档/证据/源码） |
| 暂存区 | 空（git diff --cached 为空） |
| 工具链 | rustc/cargo 1.96.1（stable），另有 1.92.0；精确 1.89 未安装 |
| python | 3.12.3，全部独立脚本以 `python3 -I` 运行 |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（与 P33..P35 相同，无新外部依赖） |
| 沙箱根 | `target/p36-durable-tx`、`target/p36-gate-sandbox`、`target/p36-oracle-sandbox`（均 gitignored） |

## B. Authorization / Scope

授权范围限定：File Store 事务身份审计、持久事务索引（不修改正式 Wire）、受限本地
Snapshot V0/V1 兼容性评估、跨进程持锁过期状态测试、受控子进程终止、快照/索引损坏
实验。未授权项全部保持：生产 Durable Backend、真实断电/块设备/挂载破坏、跨主机协议、
生产 ACK/witness、fwq 连接、正式 ABI/Wire/HashV1 分配、隐式 V0 迁移。

## C. P35 Evidence Reconciliation

P35 基线在 P36 开工前完整重跑并保持：工作区测试 2110/0、fmt 0 diff、clippy 0、
release 0 警告、27 门禁 SWEEP_FAIL=0、144 探针 144/144、verify.sh PASS、
三份历史 oracle 语料字节一致（P33 `d0093897…`、P34 `53415e40…`、P35 `83e15dd7…`）。
十项补遗写入 `evidence/AF-PHASE-P35-FINAL-EVIDENCE-ADDENDUM@1.md`，
包括 manifest 三代时间线、1011→1020 路径差、176 oracle 分类、144 探针语义、
TK/PC 证据、doctest 作用域、SHA-256 非认证、1.89 未实测与单写者作用域。

## D. Transaction Identity Audit

tk09/tk10 审计结论与 14 字段逐入口清单见
`docs/implementation/P36-DURABLE-TRANSACTION-IDENTITY-INVENTORY.md`：
V0 存储无持久去重合同（Case A 物理重写、Case B 无合同冲突接受），
其 `NO_EXACTLY_ONCE_CLAIM` 标注保持有效；P36 不修改 V0 语义，而以 V1 存储收口。
四层身份（物理 generation / 逻辑事务 / 受保护事实 / 回执）显式分离，
回执身份由 `frame_hash("p36.commit-receipt", store|tx|material|gen|rev)` 规范派生。

## E. Replay Semantics

V1 `DurableTransactionIndex::lookup` 三决策：Absent 可评估、Replay 返回既有逻辑提交
（零新 generation/事实/回执，DTI-015 保留码）、Conflict 拒绝（DTI-010）。
authority revision 漂移同判冲突（TI-07）；跨事务 permit 复用由内存 TIV 与持久
DTI-012 双重执法。实测：`ti02` 重放后 generation 恒 1、索引恒 1 条；
gate R-02 detail `DUPLICATE_FACT=0`，决定性字段
`same_tx_same_material_duplicate_facts=0`、`same_tx_different_material_successes=0`。

## F. Durable Transaction Index

`durable/tx_index.rs`：BTree 有序、长度前缀编解码、索引摘要
（tag `p36.transaction-index`）、条目交叉验证（DTI-013/014/016/038）、
确定性 roundtrip 单测。索引嵌入 V1 快照同一字节块，经既有
temp/sync/rename/dir-sync 序列原子发布，无独立索引文件、无独立发布时间窗（§4.3）。
损坏历史返回 Corrupted 并扣留句柄，永不伪造空索引（DTI-043，TI-12/13）。

## G. Snapshot Compatibility

V1 magic `AFP36LS1`/version 1 独立识别；V0 `AFP33LS0` 编解码器字节零改写。
V1 遇 V0 头返回 `LegacyV0WithoutIndex`，`admit` 对已有指针沙箱返回 DTI-039，
无隐式迁移代码路径（DTI-042）。双摘要（payload + index）解码即重算，
尾字节/截断/外 store/未知版本全部失败关闭。V0 fixture 在
`integrity_v0_fixture...` 中保持 legacy 恢复 Committed 且 V1 拒绝混合写入。

## H. Disk Head CAS

提交序列：guard 身份/epoch fence → 锁内 `read_pointer` → 内存与磁盘代际比对
（DTI-017）→ expected/disk 修订比对（DTI-018/024）→ V1 头与索引交叉验证 →
事务三决策 → 发布前第二次锁内指针读（DTI-019）→ guard 再校验 → rename。
DH-01..DH-16 全绿；跨进程 `px04`（旧期望修订 DTI-018 拒绝）、`px05`（刷新后合法提交）、
`dh07`（缺失头 DTI-021）证明权威来自磁盘而非句柄内存；
`stale_memory_handle_successes=0` 为 gate 机器字段。

## I. Cross-process Stale State

`p36-tx-child`（Cargo.toml 显式 `[[bin]]`）是行协议独立进程，子命令
head/commit/commit-wait/query。8 个 px 集成测试 + oracle 46 个
RUNTIME_PROCESS 案例：链提交、跨进程重放（同回执身份）、跨进程冲突、
陈旧修订拒绝、Found/HistoryUnknown 查询、head 裁定、受控 SIGKILL（signal=9）
后新进程重放幂等。SIGKILL 严格标注进程生命周期证据，非断电（DTI-046）。

## J. ACK UNKNOWN / Recovery

AR-01..AR-12 覆盖候选未发布、孤儿代际、ACK 丢失、重开失忆、同/异材料重放、
索引损坏、接管查询、provider UNKNOWN、旧回执比对。`DurableTransactionQuery`
仅 Found/HistoryUnknown 两态；六条禁止推断（§6.3）在 V1 路径无分支，
gate R-10/R-11 与 oracle E/J 组机器执法，ACK 丢失阶段持久化在索引条目内。

## K. Recovery Lineage

恢复五态（NotCommittedWithEvidence/PreparedOnly/CommittedV1/
LegacyV0WithoutIndex/Corrupted(DTI)）。打开时依次执行 store 身份比对、
双摘要重算、指针/快照代际一致、索引-payload 交叉验证、`reconstruct_payload`
重建受保护状态、句柄与磁盘头对齐。接管不重置 generation/epoch/消费历史
（DTI-030，dh16 代际单调、索引累积）。

## L. Snapshot / Index Corruption

10 类 §7 损坏条件映射到测试：最新快照缺失、部分索引缺失、截断索引、
索引-record 不一致、索引-permit 不一致、代际回滚、owner fence 回退（继承 KLV-017）、
完整但逻辑身份不一致快照、两个冲突候选（DLV-036 不可变命名）、V0 无法证明 V1 历史。
全部失败关闭，无静默重试或空历史重建；SHA-256 明确仅内容完整性。

## M. Residual Risks

同 UID 敌对进程可直接改写沙箱文件（advisory flock 不强制，T20 BLOCKED）；
真实断电/宿主崩溃/部分页面写回未实验（power_loss=false）；
本地幂等不覆盖 provider/网络副作用（external_eos=false）；
精确 rustc 1.89 未实测；V0 历史事务在结构上不可证明；
DTI-019/020/023/024 为防御性保留码，矩阵诚实标 STRUCTURAL。

## N. DTI Diagnostic Family

DTI-001..048 连续唯一（单测断言），分组：001..008 身份/材料、009..016 幂等/冲突、
017..024 磁盘头 CAS、025..032 ACK/恢复、033..038 完整性、039..043 兼容、
044..048 治理过度声称。DLV/LCR/KLV/AUV.. 历史族零重编号；
F49..F52 为继承的 KLV-017/018/019 与 DLV-022 跨族执法点。

## O. Independent 184-case Oracle

`tools/durable-transaction-identity-oracle.py`（stdlib，`python3 -I`）：
Expected 仅从 INV-P36-01..07 与阶段指令派生，不读 Rust 判定；Actual 新鲜执行
cargo test、gate oracle-actual、46 个独立子进程场景、156 探针工件。

| 指标 | 值 |
|---|---|
| total_cases | 184（A16 B20 C20 D20 E20 F24 G16 H16 I16 J16） |
| failed | 0 |
| runtime_cases | 132（≥120 门槛） |
| process_competition_cases | 46（≥32 门槛） |
| evidence_cases | 6 |
| structural_cases | 0（可执行案例全部绑定真实测试/gate/lib 引用） |
| tamper_self_check | PASS（15 篡改负例全部 FAIL-CLOSED） |
| cargo_lock_md5 | bb48df4897a17ca3d2281e303f6250f0 |

## P. Independent Python Oracle Tamper

15 类篡改：Expected 码改写、进程重放反转、陈旧修订接受、冲突接受、运行时测试翻转、
gate 判定中和、V1 帧合同漂移、V0 完整化假设、ACK 误推断、探针工件弱化、
损坏失败关闭禁用、外部 EOS 过度声称、SIGKILL 冒充断电、进程证据整体伪造、
治理码漂移。每个篡改在评估器中必须产生失败行，实测 tamper_failures=[]。

## Q. Fault / Threat Matrix

`p36_matrix.rs`：F52 故障行（48 DTI 一一对应 + 4 跨族）与 T30 威胁行，
每行 17/10 字段并携带 actual_test、oracle_reference、evidence_level、
remaining_blocker。维度单测（52×30、ID 唯一、DTI 码唯一）随库测试执行。
覆盖 §11 指定的 22 类威胁：重放、索引缺失/篡改、陈旧句柄、陈旧指针、
Foreign Store、epoch、revision race、ACK 丢失、崩溃重开、孤儿、错误回退、
permit 绑定、重复事实、伪造回执、代际回滚、store 替换、V0 兼容、advisory 绕过、
生产 EOS 过度声称。

## R. Release API Probe

#145..#156 追加到 `tools/release-probe/denied/src/main.rs`，针对 tx_index/tx_store/
snapshot_v1 私有模块、条目私有字段、V1 编码、磁盘头读取、损坏构造器与不存在的
EOS 方法。独立验证：**156/156 INDEPENDENTLY_VERIFIED，failed=0，
environment_failures=0**（132 legacy + 12 P35 + 12 P36）；
语义映射 147 PRIVATE_BOUNDARY / 8 PUBLIC_API_RUNTIME_GUARD / 1 ENCAPSULATION；
verify.sh 整 crate 负向构建 PASS。驱动计数常量 144→156，历史探针行为零改写。

## S. Gate 28 Execution Record

```text
durable-transaction-identity-closure model validation errors: 0
oracle verdicts: total=29 failed=0 runtime=16 runtime_process=1 evidence=4 structural=8
decisive fields:
  physical_generation_distinct_from_logical_tx = true
  durable_transaction_identity_present = true
  same_tx_same_material_duplicate_facts = 0
  same_tx_different_material_successes = 0
  disk_head_revalidated_under_kernel_lock = true
  stale_memory_handle_successes = 0
  ack_unknown_not_inferred_not_applied = true
  transaction_index_atomic_with_snapshot = true
  corrupt_history_fails_closed = true
  legacy_v0_replay_assumption = RESTRICTED_OR_REJECTED
  external_exactly_once_verified = false
  power_loss_durability_verified = false
  release_readiness = RELEASE_BLOCKED
durable-transaction-identity-closure: EXIT=0
```

28 门禁 sweep：28/28 rc=0，SWEEP_FAIL=0（27 历史门禁 oracle 计数零漂移）。
8 份投影经 export 生成并逐字节比对通过，全部携带
INTERNAL_DRAFT/NOT_WIRE/NOT_GOLDEN_FROZEN/freeze=BLOCKED/ratified=false 标记。

## T. Next-phase Inputs

1. 生产 Durable Backend 与生产 durable ACK 仍 BLOCKED，需独立授权阶段。
2. 真实断电/块层实验未做；当前仅有受控 SIGKILL 进程生命周期证据。
3. 同 UID 敌对防护需要 OS 强制机制（MAC/capability），advisory flock 不演进为强制锁。
4. 外部 exactly-once 需 provider/网络侧事务合同，本地索引不构成该证据。
5. 精确 rustc 1.89 工具链实测仍待补。
6. V0→V1 显式迁移（若未来需要）须单独审批，禁止隐式重写历史字节。
7. Gate 29+ 与后续阶段不得改写 P18..P36 语料/投影/诊断编号。

### T.1 阶段裁定

满足 AF-PHASE-P36 §20.1 全部 16 项条件（含 28 门禁、184 oracle、156 探针、
零重复事实、零冲突成功、零陈旧句柄成功、损坏失败关闭、V0 边界、冻结面保持、
治理零计数），裁定：

**`P36_LOCAL_DURABLE_TRANSACTION_IDENTITY_VERIFIED`**

适用范围严格限制为：协作式 Linux 进程、advisory flock、受控本地沙箱内的
持久事务身份、重放幂等、冲突拒绝与权威磁盘头 CAS。生产后端、生产权威线性化、
敌对同 UID 防护、真实断电持久性、外部 exactly-once 继续 BLOCKED/UNVERIFIED，
release_readiness 保持 RELEASE_BLOCKED。
