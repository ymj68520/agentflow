# P20 阶段报告：Authority Proof Binding / Audit Commit Witness / Crash-Safety Admission

> **文档编号**：AF-PHASE-P20-REPORT@1
> **日期**：2026-11-06
> **范围**：在 P19 硬化审计平面之上，将“证据已解析”收紧为“权威证明已绑定具体操作与提交”。
> **定位**：INTERNAL / NON-WIRE / NOT-FROZEN；无生产 durable backend、无签名服务、无外部 anchor。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1（待同步验证） |
|---|---|---|
| Branch / HEAD | linux/linux-primary-migration，af141eaa…cc327 不变 | 同基线 |
| Porcelain | 349（P19 终态）→ 新增 P20 文件后重新统计 | 同口径核对 |
| 聚合 md5 | 基线 `a4204f2b…`（P19）→ P20 交付消息给出新值 | 跨机一致 |
| 资源条件 | offline、locked、`-j 1`、RUST_TEST_THREADS=2 | CARGO_HOME 项目离线 vendor |
| guardian/cgroup | 未运行（无授权，三层状态保留） | 同 |

零 commit/push/merge/ratify；P18/P19 投影与门禁全部保持。

## B. 授权审计（任务 §0/§3）

- 审计起点实测：P19 `authority_sufficient()` 对 `AUTHORITATIVE_OBJECT_RESOLVED` 与
  `AUTHORITY_CONTEXT_VERIFIED` 均为 true——对象解析不等于操作授权，正是 INV-P20-01 的缺口。
- P20 新增四级 `OperationAuthorizationLevel`，仅 `ACTION_AUTHORIZATION_VERIFIED` 可放行动作；
  通用证据解析级别原样保留，两套词汇职责分离。
- 调用关系实测绘制：`PrimaryEvidenceRef + AuthorityProofContext + AuthoritySnapshot →
  AuthorityProofIssuer::issue（内部先过 SnapshotEvidenceResolver）→ 密封 ActionBoundAuthorityProof
  → check_replay/revalidate → ActionStartGate + ProofUseRegistry`。
- 无机器来源的两个上下文字段（safety overlay、baseline）以 `Option` + `unsourced_fields()`
  显式 BLOCKED，未填入任意字符串。

## C. Authority Proof（任务 §3/§4/§9）

- 密封类型 `ActionBoundAuthorityProof`：17 个私有字段、无公开构造器，proof id 由完整绑定材料
  经长度前缀帧哈希确定性派生；release 字面量构造被 E0616 拒绝。
- 重放八维：跨 action PBV-003、跨 run/epoch PBV-004、跨 scope/target/intent PBV-005、
  revision 过期/吊销 PBV-006、fence 移动 PBV-007、无来源 PBV-001/002。
- 动作前重验 `revalidate`：snapshot revision、对象 Active 状态、对象 revision、owner fence
  全部二次核对；`ProofLifecycleCandidate` 覆盖 policy revision 与 overlay 收窄，不发明 TTL。
- 单次消费 `ProofUseRegistry`：同 action 重投递可再出示，跨 action 消费 PBV-003。
- 跨平面禁令 `reject_proof_escalation_claim`（PBV-002）：proof 不签 grant、不扩 delegation、
  不造 journal fact、不跳 fence。
- TOCTOU 声称边界：仅 `MODEL_REVISION_BINDING_VERIFIED`；跨进程线性化保持
  `PRODUCTION_AUTHORITY_LINEARIZATION_BLOCKED`。

## D. Commit Witness（任务 §5，INV-P20-02/03）

- 五级 `CommitStatusLevel` 严格序；前两级 `is_committed()==false`，冒充提交 PBV-011；
  模型提交冒充 durable PBV-012；test witness 入生产门禁 PBV-013；最高级无构造路径。
- `TestCommitAuthority` 维护可查询 `ModelCommitFact` 日志与单调 `commit_generation`：
  `accept_append → commit_in_model（读取真实 stream 记录）→ issue_test_witness`。
- `verify_witness` 13 项核对：环境/状态/fact generation/stream/seq/digest/append identity/
  action/intent/run/epoch/revision，逐项有独立诊断。
- 密封 `AuditCommitWitness` 私有字段；调用方无法自造 `committed=true`；
  C13 同 witness 服务第二动作 → PBV-010（INV-P20-03）。

## E. Action Start Gate（任务 §6）

- 复用 P19 十二状态 `ProtectedActionMachine`，未新建第二套状态机；`ActionStartGate` 只做准入。
- 双证明：action-bound proof（重验+登记）与 action-bound witness（仅 pre_action_durable 路径必须）。
- 拒绝诊断分家族：AUV-011（运行性）、AUV-012（授权性）与 PBV-001..015 明确区分；
  全部 12 个 C 组 oracle 与 13 个集成测试断言拒绝路径 `admitted_count` 为 0。
- `primary_evidence_sufficient` 路径不要求 witness，recorder 可用性只影响后续投影；
  `ExecutionEnvironment::Production` 下 test witness 恒定 PBV-013，生产路径 P20 全程阻断。
- 冲突红投递（同 action 不同 intent）PBV-015；UNKNOWN/reconciliation 再准入 PBV-014（INV-P20-04）。

## F. P8/P9 Integration（任务 §8）

- `EVIDENCE_CONTEXT_MATRIX`：11 行 × 13 属性，逐行对应真实类型
  （`ExactEffectIntent`、`PolicyDecision`、`DelegationGrant`、`EffectGrant`、
  `ProviderDispatchRecord`、`EffectReceipt`、`RunOwnershipRecord`、`JournalWriterFence`、
  `ResourceHandle`、`UsageEvidence`，以及缺源的 RunAdmissionRecord）。
- 无默认放行：BLOCKED 单元显式标注；RunAdmission 行六个绑定单元全 BLOCKED、proof 资格 INELIGIBLE。
- 真实类型测试（dev-dependency）：`ObservedReality::StillUnknown`、`ExecutionEpoch`、
  `RunOwnerGeneration`、`RunIdentity` 均经真实 crate 引用；epoch 与 owner generation 不可互换。
- STILL_UNKNOWN 不被任何 proof/witness/repair 路径改写（AUV-013/AHV-016/PBV-014 三层守卫）。

## G. Crash Safety（任务 §7/§17）

- 16 个 `CrashFaultPoint`（C1–C16）+ 纯函数 `evaluate_recovery` + `canonical_inputs`，
  覆盖 recorder 可用到 outcome ACK 丢失、接管、要求变化、对账证据不足的完整窗口。
- 信息性判定（C3/C7）不伪造错误码；阻断判定全部带 PBV 码与 forbidden_transition/recovery_requirement。
- `P20_FAULT_MATRIX`：16 行 11 属性，编号连续、test+oracle 双映射，与 P18 F01-F18、
  P19 P19-F01..F16 零碰撞。
- exactly-once：`start_counter==1` 仅支持 `MODEL_ACTION_DEDUPLICATION_VERIFIED`；
  `EXTERNAL_EXACTLY_ONCE_UNVERIFIED` 保持。

## H. Trusted Head（任务 §10）

- 新增 `check_current`/`verify_stream_at`：reference 版本过期/冲突 → AHV-012，旧 reference
  不能钉新 segment；stream/seq/digest 错误仍为 AHV-012。
- head↔witness 非互换：`reject_head_as_commit_witness` 固定 PBV-019（P20-F13）。
- authenticated/external anchor 构造器恒 AHV-013；整链+本地 reference 同改的攻击边界仍由
  `TRUST_BOUNDARY` 常量显式声明。

## I. Legal Hold / Correction / Incident（任务 §11）

- Hold：密封 `HoldOperationProof` 绑定 hold_id/operation/revision/scope；place 证明不能 release、
  hold A 证明不能用于 hold B（PBV-016），revision 过期 PBV-006；P19 credential 路径保留。
- Correction：`CorrectionAuthority` 绑定 stream 身份材料+seq+evidence；跨 stream PBV-017；
  `authorized:` 字符串降级为格式辅助，旧 `append_correction` 行为保留（缺前缀 AUV-014）。
- Incident：`IncidentCauseBinding` 绑定 incident/evidence 身份与 run/epoch 且要求权威 verdict；
  通用 authority_sufficient 不能验证任意 incident（PBV-018）；P19 `verify_cause` 保留。
- 历史仍只追加：repair backfill、correction、hold 独立权威、六平面分类全部不变。

## J. Compatibility（任务 §18，八维 + 迁移清单）

- 全部为增量收紧：P19 接口零删除，P18/P19 测试零改动通过；无 wire/ABI/domain 变化。
- 迁移表（见 `runtime-proof-compatibility-p20.md` §2）覆盖 verdict→proof、DualGateVerdict→
  ActionStartGate、DurableWitness→AuditCommitWitness、hold/correction/incident 结构化授权、
  head 生命周期检查。
- P20 八投影均带 `previous_draft` 溯源 P19 目录；P19 九投影字节不动、audit-hardening 门禁继续校验。

## K. Readiness（模型声称，实测）

允许且有实证（投影 allowed_claims）：
`AUTHORITY_PROOF_BINDING_MODEL_VERIFIED`、`AUDIT_COMMIT_WITNESS_MODEL_VERIFIED`、
`ACTION_START_GATE_MODEL_VERIFIED`、`CRASH_RECOVERY_INVARIANT_VERIFIED`、
`RELEASE_PROOF_API_ISOLATION_VERIFIED`。
禁止（forbidden_claims，无构造路径）：
`PRODUCTION_DURABLE_COMMIT_VERIFIED`、`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED`、`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、
`PRODUCTION_SECURITY_CONFORMANCE_VERIFIED`、`RUNTIME_WIRE_FROZEN`。

## L. Test Gate（本地实测，fwq 待同步）

| 命令 | 本地结果 |
|---|---|
| `cargo fmt --all -- --check` | FMT_CLEAN |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 error/0 warning |
| 12 个 spec-check 子命令 | 全 EXIT=0（含 audit-proof-binding：model 0、oracle 68/68、8 投影零漂移、RELEASE_BLOCKED） |
| 全工作区测试 | **1461 passed / 0 failed / 0 ignored，178 结果行，EXIT=0**（P19：1371/170 行） |
| 新增测试 | 审计 crate 73 集成（7 文件）+ af-spec 14 + 3 compile_fail doctest = 净增 90 |
| Python oracle | 68 case（A12/B10/C12/D11/E5/F5/G6/H7），全 BLOCKED，再生 md5 一致 |
| release probe | allowed 构建；denied 实测 E0603/E0433/E0599/E0605/E0616/E0596/E0308 七类性质，E0432 环境错误显式拒收 |
| release profile | `cargo build --release -p af-audit-runtime` 成功 |

## M. Readiness（门禁实测）

P10 readiness 聚合仍为 `RELEASE_BLOCKED`；MachineRegistered 计数断言为 0；
RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
`PRODUCTION_DURABLE_COMMIT_BLOCKED` 与 P19 `DURABLE_AUDIT_NOT_VERIFIED` 并存。

## N. 架构不变量（proof/witness 侧）

- 证明只做证据核验，不创造任何权威事实（grant/delegation/journal/fence/incident 全禁）；
- 密封类型私有字段 + 唯一签发路径 + 编译期探针三层防伪造；
- witness 必须对应真实 stream 记录与可查询 fact，调用方布尔不被接受；
- head 引用与 commit witness 类型不可互换（E0308 编译证据 + PBV-019 运行证据）。

## O. 风险与阻断（模型侧）

- Rust 私有边界不防进程内任意代码执行/存储篡改，攻击模型已写入投影与文档；
- safety overlay、baseline、正式 TTL 无机器来源，仅能以 BLOCKED 标注；
- 单进程 `ProofUseRegistry` 不是跨进程消费台账，重复消费的最终防线仍待 durable 后端。

## P. 架构不变量（全局冻结侧）

- 22 Journal Event / 11 Command / 13 Opcode / 5 Decision / 775 ABI / 74 SpecificationId /
  531 规则 / 14 HashV1 domain 全部零修改；Journal/Reducer/P3 生产身份算法零修改；
- P17 `PROPOSED_COMPILER_ALIGNMENT_PATCH.applied=false`、WIRE_LOCATION_UNDECIDED、CC17-05 保持；
- P18 F01-F18、P19 P19-F01..F16/AHV/AUV 词汇零修改；无第 15 digest domain、无 AFIDL/ABI 分配、
  无外部新依赖（仅使用既有 sha2/hex/serde_json 与 dev-dependency）。

## Q. 风险与阻断（生产侧，任务 §21 清单保持）

Production Durable Recorder、跨进程 Authority Store、RunAdmissionRecord 正式合同、
Real External Effect Executor、Cryptographic Trusted Head/External Anchor、
Legal Hold/Incident 正式 Wire Schema、Audit Record Shape AFIDL、Durable Backend 设计准入
全部缺失或阻断；C-4、NAMING-1、P3 publishable blocker、TODO-RETRIEVE-001..004 保持；
guardian/cgroup 未运行。

## R. 下一阶段输入（任务 §9.2/§15.4，可直接审查的最小事项）

1. Authority Proof Shape 是否具备正式机器合同的前置条件（字段齐备性与 BLOCKED 缺口清单）；
2. Audit Commit Witness Durable Backend 准入：原子性/线性化/fence 要求与兼容边；
3. Action State 持久语义裁定：UNKNOWN 状态的跨进程重建合同；
4. ProofLifecycle 正式时间语义（安全 overlay 收窄、policy revision 的来源合同）；
5. Legal Hold/Incident Cause 的正式 Schema；
6. Durable Backend 受限原型审查边界（不得回写生产声称）；
7. 跨进程 Proof 消费台账与重放防护的正式设计。

---

**P20 在此停止。未经单独授权不进入 P21；Commit/Push/Merge/RATIFIED 均未发生，RELEASE_BLOCKED。**

---

## 证据补遗（2026-11-06，P21 §1.1 基线复核回填）

P21 启动前两机实测复核（非报告转述）：

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| HEAD | af141eaa…cc327 | af141eaa…cc327（一致） |
| porcelain / tracked M / untracked | 381 / 17 / 364 | 381 / 17 / 364（一致） |
| 聚合 md5 | `87aa5d9c4da37cc7c0b42a499898b8c2` | `87aa5d9c4da37cc7c0b42a499898b8c2`（一致） |
| 全量测试 | 1461 passed / 0 failed / 0 ignored，178 结果行 | 同；178 测试二进制逐机计数对账一致 |
| 12 spec-check | 全 EXIT=0 | 全 EXIT=0 |
| release probe | PASS（7 类错误性质） | PASS |
| oracle 语料 md5 | `c9ae8ef25ee265d40f3dcf13efef619e` | 相同（fwq 独立 `python3 -I` 再生成） |

因此 L 节“fwq 待同步”表述由本补遗正式回填为**双机实测一致**；P20 机器投影字节未做任何改动。
