# P18 — Audit / Incident / Security Evidence Plane & Integrity Conformance

> **文档编号**：AF-PHASE-P18-REPORT@1
> **日期**：2026-11-06
> **范围**：独立 Audit/Incident/Security Evidence 内部运行模型——Primary Evidence 引用纪律、AuditStream/AuditSeq、
> tamper-evident draft hash chain、Segment Seal/Merkle、两类 recorder 写路径、Repair/Correction/Legal Hold、
> 六平面 Incident 分类、18 行故障矩阵、独立 Python oracle 与第十个 spec-check 门禁。
> **定位**：新内部 crate `af-audit-runtime`（仅依赖 af-core + sha2/hex）；无正式 AFIDL/ABI/domain 新增，
> 无生产 durable backend、无签名/外部 anchor、无 Journal/Reducer/P3 生产算法修改。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同（实测 `git rev-parse HEAD` 一致） |
| P18 起点（两机实测一致） | 270 porcelain（254+16），聚合 `1b99dc77…`，1243 passed/0/0，153 result 行，9 门禁 | 同（四指标逐项一致） |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同（CARGO_HOME 指向项目离线 vendor） |

新增/修改（仅最小 Cargo 变更：workspace 成员 + af-spec 路径依赖 + lockfile 新成员条目，无外部新依赖版本）：

| 文件 | 性质 |
|---|---|
| `crates/af-audit-runtime/`（新 crate） | 10 源模块：lib（AUV-001..020）、evidence、stream、integrity、segment、recorder、repair、incident、projection、invariants、fault_injection |
| `af-audit-runtime/tests/`（10 文件） | static_surface 6、evidence_boundary 8、audit_stream 8、integrity_chain 10、segment_seal 6、recorder_gate 8、repair_retention 5、incident_classification 6、cross_plane 5、crash_matrix 3，共 **65 测试** |
| `af-spec/src/runtime_audit_evidence.rs` | AUV 校验器、8 投影、44-case oracle runner、主校验器 |
| `af-spec/src/bin/spec-check.rs`、`lib.rs`、`Cargo.toml`、根 `Cargo.toml`、`Cargo.lock` | 第十子命令 `audit-evidence`（8+1 只读 export）、模块/成员注册 |
| `af-spec/tests/audit_evidence.rs` | **20 测试**：清单 1-64 映射 + 三类篡改负例 + P17 阻断保持 |
| `tools/audit-integrity-oracle.py`（stdlib） | 44 case，实验 A-G，freeze_eligibility=BLOCKED |
| `drafts/runtime-audit-evidence/` | 8 份字节钉死投影 + 1 Python 语料 + README |
| 7 份主题文档 + coverage §22 + 本报告 | 新增 |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. 授权审计

P18 授权仅限内部模型、内存确定性模拟、测试故障注入、draft hash chain/seal、独立 oracle 与未注册投影。
未新增设计授权；仓库无 RATIFIED 写入路径。明确拒绝：正式 AFIDL/ABI、正式 digest domain、把内部 SHA-256 宣称为 HashV1、
修改 Canonical Journal/Reducer/Journal Event Variant、生产 durable backend、真实审计/签名/anchor 服务、
生产合规声称、开放任何发布门。AUV-018/019/020 守卫 provenance、registry 与发布门。

## C. Primary Security Evidence（任务 §4）

11 行 inventory（十二属性）覆盖 P5/P8/P9 真实类型：EffectIntent、PolicyDecision、DelegationGrant、ObligationEvidence、
EffectGrant、ProviderDispatchRecord、EffectReceipt、RunOwnership/Fence、ResourceHandle、Budget/Usage；
**RunAdmissionRecord 是唯一 MISSING_PRIMARY_EVIDENCE_SOURCE**（`inventory_integrity()` 断言恰好 1 缺源、0 durable 声称）。
`PrimaryEvidenceRef` 无授权方法；unknown type/缺源 AUV-002、digest 不符 AUV-006、敏感材料（五类 marker）AUV-002。
持久性三级中 `PRIMARY_EVIDENCE_DURABLE_VERIFIED` 无构造路径。

## D. AuditStream / AuditSeq（任务 §5）

`AuditStreamKey` 三维分区；`AuditSeq` per-stream 从 1 连续，容器无全局序 API，与 journal 序列类型不可互换。
append 执行 CAS head 校验（stale → AUV-005）、连续 seq、previous digest 链接、evidence 校验与幂等：
同键同材料返回原记录、同键异材料冲突。测试覆盖并发线性化语义（确定性 CAS，无 sleep/竞态）、多 stream 独立 genesis。

## E. Hash Chain Integrity（任务 §6）

`DraftAuditDigest` 与注册 digest 类型隔离；`reject_registered_domain_claim` 对 HashV1 声称返回 AUV-007，14 domain 零修改。
分帧 `tag || u32-be(len) || bytes` 消除拼接歧义。篡改族全部可执行检测：字段 mutation（AUV-006）、中间删除/重排/
prev-digest/genesis 替换（AUV-005）；truncation 在可信旧 head 下可检测（AUV-008 场景）。
**边界如实记录**：无可信 head/seal/anchor 时，整链重写后重算所有链接超出链自身检测能力
（`UNVERIFIED_WITHOUT_TRUSTED_ANCHOR`，TAMPER_PROOF/ALL_DELETIONS_DETECTABLE 声称被 AUV-008 拒绝）。

## F. Segment Seal / Merkle（任务 §7）

固定 draft 算法：framed leaf、left/right 升序 internal node、奇数叶原样提升、空段专用 root。
`AuditSegmentCandidate` 强制连续 range 与 digest 计数（AUV-009）；`MerkleProofCandidate` 包含证明逐路径验证（AUV-010），
侧标记 bug 在实现期被独立 Python 复现定位并修复。Seal 固定 SIGNATURE_NOT_IMPLEMENTED 与
EXTERNAL_ANCHOR_NOT_AVAILABLE；TEST_ONLY_TRUST_ANCHOR 显式标注且验证移除后能力降级；普通 SHA-256 不冒充签名。

## G. Audit Projection（任务 §8）

`AuditProjection` 纯派生：narrative + evidence-kind→seq 索引，可 `rebuild` 且与 `from_stream` 相等；
无 evidence 的 projection input 被拒（AUV-002）；投影失败不回写 Primary Evidence，不合成授权事实；
敏感信息筛查在 stream/evidence 两层执行。

## H. Recorder Gate（任务 §9）

两条写路径：`primary_evidence_sufficient`（证据已存在，离线 → RepairNeeded，证据不变）与
`pre_action_durable`（高权限动作先提交 durable audit）。recorder 离线 → AUV-011 且 protected_action_count=0；
policy deny → AUV-012，两类失败测试严格区分。CrashPoint 三态：BeforeCommit 无记录动作不启动、
AfterCommitBeforeAck 同键重投递返回同 seq 无重复动作、AfterAck 正常计数。durable witness 显式 TEST_ONLY，
真实 pre_action_durable 资格 BLOCKED。

## I. Repair / Backfill（任务 §10）

`plan_repair`/`execute_repair` 只接受可验证 Primary Evidence（空证据 AUV-013），backfill 在当前 head 追加、
永不历史插入，重复执行幂等（`newly_appended=false`）；repair 不批准曾被拒绝的动作、不改写 PolicyDecision/Grant。
故障矩阵 F01-F18 全部映射到确定性注入与真实测试引用。

## J. Correction / Legal Hold（任务 §11/§12）

Correction 是新 `AUDIT_CORRECTION` 记录：原记录 digest 测试比对不变，未授权上下文/幽灵目标 AUV-014。
Legal Hold 是独立 authority object：place/release 需 `legal-hold-authority:` 来源，激活时 cleanup AUV-015；
index/projection 重建不解除 hold。保留年限/辖区/WORM 认证/生产签名解除规则全部缺源，不自行规定。

## K. Runtime Incident（任务 §13）

六平面严格分离；10 个内部 incident kind（v6 §24.15 六名称逐字保留 + Security/Compatibility/Storage/Audit 扩展），
无一落在 SemanticFailure/ControlTermination 平面。`detect` 即 OPERATIONAL_GATE_HALTED，转换只更新 incident 自身 disposition；
AUV-016 拒绝合成 workflow failure、AUV-017 拒绝 reducer 输入。RecoveryBlocked/WaitingQuota/RecorderUnavailable/
WorkerLost 经 OperationalConditionKind 归入非 incident 平面；四视图 projection 不合并。

## L. Cross-module Integration（任务 §14）

链路 A 正常证据链（audit 只引用 EffectGrant）；链路 B 证明 audit 不能把 STILL_UNKNOWN 修成 NOT_APPLIED（AUV-013）；
链路 C 使用真实 af-durability fencing 类型证明 takeover 不改 audit history、不授予 effect 权限、AuditSeq 与
ExecutionEpoch/RunOwnerGeneration 无转换；链路 D pre_action_durable 零计数 fail-closed。依赖方向无环：
af-audit-runtime → af-core；af-spec → af-audit-runtime；运行时 crate 仅以 dev-dependency 出现在集成测试。

## M. Independent Oracle（任务 §15）

`tools/audit-integrity-oracle.py` 仅 stdlib，独立重推 seq/chain/segment/recorder/repair/incident/cross-plane 规则；
44 case（A=6/B=8/C=6/D=6/E=6/F=7/G=5），每条含 §15.2 全部 provenance 字段且 freeze_eligibility=BLOCKED。
Rust runner 44/44 通过；expected 篡改（CHN-02）产生失败 verdict，provenance 改写、GOLDEN_FROZEN 冒充、
marker 缺失均被 AUV-018 拒绝。P12–P17 既有 oracle（60/12/14/53/43/55）全部继续通过，层级不混计。

## N. Crash Matrix（任务 §16）

18 行九属性矩阵（fault_point/primary_evidence_state/audit_state/protected_action_state/recovery_action/
allowed/forbidden/invariant/test_reference），fault id 连续 F01..F18，无 sleep/网络/随机注入；
关键边界 F08（UNAVAILABLE≠DENIED）、F15（无 anchor 不夸大检测）、F18（takeover 不授权）有专项断言。

## O. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | FMT_OK | FMT_OK（`/tmp/p18-fwq-gates.log`） |
| 原九个 spec-check 子命令 | 全 EXIT 0（投影零漂移，oracle 60/12/14/53/43/55 不变） | 全 EXIT 0（`/tmp/p18-fwq-gate-*.log`，计数逐项相同） |
| `spec-check audit-evidence` | EXIT 0：0 model error / 44 oracle / RELEASE_BLOCKED | EXIT 0：0 model error / 44 oracle / RELEASE_BLOCKED |
| Python `tools/audit-integrity-oracle.py` | 44 case 独立重生成确定性 | 独立重生成确定性；跨机 corpus md5 一致（digest 不嵌入报告） |
| workspace clippy `-D warnings` | EXIT 0（CLIPPY_OK，`/tmp/p18-clippy-local.log`） | EXIT 0（CLIPPY_OK，`/tmp/p18-fwq-clippy-test.log`） |
| workspace test | **1328 passed / 0 failed / 0 ignored，166 result 行，EXIT=0**（`/tmp/p18-full-test-local.log`） | **1328 passed / 0 failed / 0 ignored，166 result 行，EXIT=0**（`/tmp/p18-fwq-clippy-test.log`） |

净增 85 测试：af-audit-runtime 65 + af-spec audit_evidence 20；af-audit-runtime 无 lib 单测（逻辑全在集成测试）。
双机缓存纪律（任务 §1.2）：fwq 同步后对新增/修改测试源执行 `touch` 强制重编译，并逐二进制对账测试清单
（af-audit-runtime 10 个测试文件与 af-spec audit_evidence 全部参与编译，计数与本地完全一致）。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（未授权恢复）；③ 受监管正式 Gate 不可标记，BLOCKED。

## P. Readiness（实测）

`RATIFIED_DECISIONS=0`、`FIELD_CLOSED=0`、`MACHINE_REGISTERED=0`、`CONFORMANCE_FROZEN=0`、
`AUDIT_INTEGRITY_MODEL_VERIFIED` 级别仅限模型/不变量/边界/oracle 四允许声称；
`DURABLE_AUDIT_VERIFIED`/`PRODUCTION_AUDIT_VERIFIED`/`EXTERNAL_ANCHOR_VERIFIED` 等禁止声称；
聚合 `RELEASE_READINESS=RELEASE_BLOCKED`；P3 publishable 三 blocker 原样。

## Q. 架构不变量

Audit 不驱动 Reducer、不签发 EffectGrant、不替代 PolicyDecision/Primary Evidence；Incident 不变成 Workflow Failure；
AuditSeq ≠ JournalSeq；无新 Journal Event（22）/Command（11）/Opcode（13）/Decision（5）/digest domain（14）；
Frozen ABI（775）/SpecificationId（74）/规则（531）未改；P3 发布门、P10 release gate、P17 补丁 applied=false 与
WIRE_LOCATION_UNDECIDED 保持；HEAD 不变，零 Commit/Push/Merge。

## R. 风险与阻断

Audit Record Shape AFIDL 缺失；Audit Hash Domain/Canonical Bytes 未授权；Trusted Anchor/Signature 未实现；
Production Durable Audit Recorder 缺失；Legal Hold 正式 Authority Schema 缺失；Incident Wire Schema 缺失；
RunAdmissionRecord 缺失；P17 PATCH_PARTIAL/WIRE_LOCATION_UNDECIDED/CC17-05/Edge Identity 三缺源/隔离因果保持；
C-4、NAMING-1、P3 blocker、TODO-RETRIEVE-001..004、TODO-ARTIFACT-006、guardian/cgroup。

## S. 下一阶段输入

可申请人工裁定：① Audit Record Shape 与 AuditSeq/Stream Identity 正式机器契约；② 是否新增 Audit Digest Domain
及其兼容成本；③ Trusted Head/Segment Seal 的权威与算法前置；④ Pre-action Durable Backend 准入；
⑤ Incident 分类与机器状态正式对应；⑥ Legal Hold Authority Schema；⑦ Audit Integrity Golden/Oracle Freeze 依赖。
每项状态在机器投影可追踪；未授权前不进入 P19。

**P18 在此停止。未经另行授权不 Commit/Push/Merge、不写 RATIFIED、不改正式 Registry/ABI/Domain、不改 Canonical Journal、
不更新 Golden、不重物化 Analysis8、不连接真实审计/签名服务、不启用生产 Durable Backend、不进入 P19。**
