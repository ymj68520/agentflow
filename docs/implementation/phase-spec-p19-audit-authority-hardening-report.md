# P19 — Audit Authority Hardening / Crash-Safety Preflight / Trusted Integrity Boundary

> **文档编号**：AF-PHASE-P19-REPORT@1
> **日期**：2026-11-06
> **范围**：对 P18 Audit/Incident 内部模型做安全硬化——故障注入编译期隔离、Primary Evidence 权威解析、
> 受保护动作独立状态机与崩溃安全、Trusted Head 独立参考、Legal Hold 去字符串化、Repair 权威门禁、Incident 根因三级、
> 16 行硬化故障矩阵、独立 Python oracle 与第十一个 spec-check 门禁。
> **定位**：不新增 Audit 功能数量，只收紧既有能力；无正式 AFIDL/ABI/domain、无生产 durable/签名/anchor、无 Journal/Reducer/P3 算法修改。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同（实测 `git rev-parse HEAD` 一致） |
| P19 起点（两机一致） | 314 porcelain（297+17），聚合 `b1bf7456…`，1328 passed/0/0，166 result 行，10 门禁 | 同（四指标逐项一致） |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同（CARGO_HOME 项目离线 vendor） |

新增/修改（无外部新依赖；仅 af-audit-runtime 内部模块与 af-spec 校验器扩展）：

| 文件 | 性质 |
|---|---|
| `af-audit-runtime/src/hardening.rs`（新） | AHV-001..021、四类保证等级词汇、P19-F01..F16 矩阵（11 属性） |
| `af-audit-runtime/src/resolver.rs`（新） | AuthoritySnapshot/Object、四级 EvidenceResolutionLevel、SnapshotEvidenceResolver、context 绑定 |
| `af-audit-runtime/src/action.rs`（新） | ProtectedActionIdentity、12 状态机、DualGateVerdict、UNKNOWN 重试阻断、模型去重标记 |
| `af-audit-runtime/src/trust.rs`（新） | TrustedHeadReference 独立参考、五级 head 保证、authenticated/external 不可达构造器 |
| `fault_injection.rs` / `stream.rs`（改） | 模块与 `records_mut_internal` 整体 `#[cfg(test)]`；新增公共纯验证器 `verify_record_material` |
| `segment.rs`（改） | 删除 `with_test_anchor(&str)`，替换为 `with_test_reference` |
| `repair.rs`（改） | HoldAuthorityCredential/Resolver 取代字符串前缀；execute_repair 强制 authority verdict |
| `incident.rs`（改） | IncidentCauseLevel 三级 + verify_cause 权威门禁 |
| `af-audit-runtime/tests/`（新 3 + 改造 4） | evidence_resolver 9、action_machine 6、trusted_head 6；integrity/repair/segment/audit_evidence 策略 B 改造 |
| `tools/release-probe/`（新） | allowed/denied 脱离 workspace 探针 + verify.sh（断言 E0603/E0624/E0599/E0605 失败性质） |
| `af-spec/src/runtime_audit_hardening.rs`（新） | 校验器、36-case oracle runner、8 投影 |
| `af-spec/src/bin/spec-check.rs`、`lib.rs` | 第十一子命令 `audit-hardening`（8+1 export） |
| `af-spec/tests/audit_hardening.rs`（新） | 15 测试：清单映射 + 篡改负例 + 治理保持 |
| `tools/audit-hardening-oracle.py`（新） | 36 case（A5/B6/C5/D5/E4/F5/G6），全 BLOCKED |
| `drafts/runtime-audit-hardening/`（新） | 8 投影 + Python 语料 + README（含 previous_draft 溯源 P18） |
| 7 主题文档 + coverage §23 + 本报告 | 新增 |

终态聚合 hash 见交付消息（不入报告正文）。

## B. 授权审计

授权范围：内部实现修改、API 可见性收紧、P18 故障注入测试重构、最小解析接口、内部状态机、测试可信参考、release 负向测试、af-spec 校验器扩展。
明确未授权并保持阻断：真实外部 Provider、真实高权限动作、生产 Durable Backend、DB/KMS/HSM/外部 Audit Service、正式签名/External Anchor、
AFIDL/ABI 分配、Digest Domain Registry 修改（14 不变）、内部摘要升级 HashV1、Canonical Journal/Reducer/Journal Event 修改、RATIFIED、Frozen Golden、Analysis8。
AHV-020/021 守卫成熟度与发布门。

## C. API Surface（任务 §3）

P18 风险实证：`pub mod fault_injection` 与 `#[doc(hidden)] pub records_mut_for_fault_injection` 在普通 release 依赖方可命名。
P19 三层隔离：**A** 故障模块整体 `#[cfg(test)]`、访问器 `pub(crate)` test-gated，crate 内单测覆盖五类篡改；
**B** 公共纯验证器 `AuditStream::verify_record_material`，外部测试构造独立损坏副本验证，原链不可变；
**C** `tools/release-probe` 双探针（自带 `[workspace]` 脱离工作区），denied 探针实测报
`E0603 module fault_injection is private`、`E0624 method records_mut_internal is private`、
`E0599 no method with_test_anchor`、`E0605 non-primitive cast`；allowed 探针构建成功。另含 3 个 `compile_fail` doctest 进入常规测试运行。

## D. Primary Evidence Resolver（任务 §4/§5）

四级状态 REFERENCE_WELL_FORMED → DIGEST_SELF_CONSISTENT（自证上限，不权威）→ AUTHORITATIVE_OBJECT_RESOLVED →
AUTHORITY_AND_CONTEXT_VERIFIED（后两级 authority_sufficient）。Resolver 只从 `AuthoritySnapshot`（固定 TEST_ONLY marker）取对象，
检查 kind/crate 存在性、snapshot revision（AHV-007 stale）、对象存在（AHV-003）、source（AHV-004）、digest（AHV-005）、
Revoked/Expired（AHV-007）、run/epoch/scope（AHV-006）。RunAdmissionRecord 仍 MISSING_PRIMARY_EVIDENCE_SOURCE；
无跨进程 Authority Store，TOCTOU 靠 revision 绑定缓解，彻底消除列入后续 durable 前置。

## E. Evidence Authenticity

“Untrusted caller 提供 object + digest(object) → AUTHORITY_VERIFIED”路径被类型系统阻断：resolver 不读取调用方来源字符串，
只匹配 snapshot 注册对象的 material digest；自洽输入无对象时停在 DIGEST_SELF_CONSISTENT 并带 AHV-003。
Digest 全程 INTERNAL_AUDIT_SHA256_DRAFT，注册域声称仍 AUV-007。

## F. Privileged Action Lifecycle（任务 §6）

`ProtectedActionIdentity { action_id, delivery_id }` 与审计幂等键分离，混用 AHV-008；机器按 action_id 键控，redelivery 不产生第二次 start。
12 状态覆盖 commit→ready→started→observed/unknown→reconciliation→terminal 与 REJECTED/BLOCKED；
UNKNOWN/RECONCILIATION retry_forbidden，盲重试 AHV-009；拒绝路径 start_counter=0；
最强声称 MODEL_ACTION_DEDUPLICATION_VERIFIED，EXTERNAL_EXACTLY_ONCE_UNVERIFIED 固定。

## G. Crash Safety（任务 §6.4/§7.4）

Before Commit 无记录不启动；Commit/ACK 丢失同键 redelivery 幂等（F05）；Start 后 Outcome 丢失 → UNKNOWN 阻断（F06/F07）；
takeover 期间 UNKNOWN 保持（F08）；stale authority（F04）与 recorder 离线（AHV-010）独立于 policy denial（AUV-012）。
P19-F01..F16 每行 11 属性且同时映射 test_reference 与 oracle_reference，全部确定性注入、无外部效果。

## H. Recorder Gates（任务 §7）

`evaluate_gates` 独立计算 authority_sufficient（policy && resolver 权威）与 pre_action_durability_satisfied
（pre_action_durable 路径要求 recorder 可用；primary_evidence_sufficient 路径不要求），禁止合并为单布尔。
TEST_ONLY witness 不可冒充生产 durable（AHV-011 词汇保留）；真实 pre_action_durable 资格继续 BLOCKED。

## I. Trusted Head（任务 §8）

五级保证；字符串 label 构造器删除。`TrustedHeadReference::new_test_reference` 要求 stream + 独立 expected digest + seq（0 拒绝 AHV-012）
+ 固定 provenance + version；verify_stream 先自检链再比对独立参考，错误 stream/seq/digest 均 AHV-012。
`authenticated`/`external_anchor` 构造器恒 AHV-013；整链重写在无独立参考时仍不可检测（TRUST_BOUNDARY 常量显式声明，F10）；
四类攻击者能力边界写入投影，不宣称抵御全部攻击。

## J. Segment Seal（任务 §9）

P18 Merkle draft 算法（奇数叶提升、空段根、framed leaf/node）不变；seal 改接 TrustedHeadReference；
proof 路径长度/stream 绑定经 segment_seal 测试与 SEG/SURF oracle；无签名冒充（SIGNATURE_NOT_IMPLEMENTED、EXTERNAL_ANCHOR_NOT_AVAILABLE 保持）。

## K. Legal Hold / Repair（任务 §10/§11）

Hold 四级（WELL_FORMED→RESOLVED→SCOPE_VERIFIED→AUTHORIZED）；place/release 必须出示 resolver 注册的七字段 credential，
未注册/scope 不符 AUV-015（oracle HOLD-01/03），激活 hold 阻断 cleanup（HOLD-02 的 AUV-015 是预期阻断）。
Repair 必须带 authority-sufficient verdict（AHV-016）；append-only、不改历史/Policy/Grant、不重写 STILL_UNKNOWN 全部保持；
correction 仍为新记录且原 digest 不变。

## L. Incident / Cross-plane（任务 §12/§13）

Cause 三级，detect 默认 UNVERIFIED，verify_cause 需权威解析（AHV-016）；六平面与 P8 STILL_UNKNOWN 边界保持；
P8/P9 真实类型集成（cross_plane 5 测试）证明 takeover 不授 effect、AuditSeq 与 ExecutionEpoch/RunOwnerGeneration 无转换路径；
Audit 不进 Reducer（AUV-017/AHV-019）、不签 Grant（AUV-002）、Incident 不合成 Failure（AUV-016/AHV-018）。

## M. Independent Oracle（任务 §15）

`audit-hardening-oracle.py` 仅 stdlib，36 case 七实验（A5/B6/C5/D5/E4/F5/G6），预期从 v6 权威边界独立推导；
Rust runner 36/36 通过；expected 篡改（ACT-05）、provenance 冒充、GOLDEN_FROZEN、marker 缺失四类负例均被 AHV-020 拒绝。
P12–P18 既有 oracle（60/12/14/53/43/55/44）全部继续通过，层级不混计；P18 语料字节不变。

## N. Compatibility（任务 §19.1）

P18 八投影保持字节钉死（audit-evidence 门禁持续校验）；P19 投影 previous_draft 字段记录来源、语义差异与安全理由。
内部 API 迁移表见兼容性文档；无 wire/ABI/domain 变化，无外部消费者（crate 未发布）；测试总量净增。

## O. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | FMT_OK | FMT_OK（`/tmp/p19-fwq-validation.log`） |
| 原十个 spec-check 子命令 | 全 EXIT 0（oracle 60/12/14/53/43/55/44 不变） | 全 EXIT 0（计数逐项相同） |
| `spec-check audit-hardening` | EXIT 0：0 model error / 36 oracle / RELEASE_BLOCKED | EXIT 0：0 / 36 / RELEASE_BLOCKED |
| Python `audit-hardening-oracle.py` | 36 case 确定性重生成 | 确定性重生成；跨机 corpus md5 一致（digest 不嵌入报告） |
| release probe | allowed 构建、denied E0603/E0624/E0599/E0605 | allowed OK、denied 同性质错误，probe PASS |
| workspace clippy `-D warnings` | EXIT 0（CLIPPY_OK，`/tmp/p19-clippy-local.log`） | EXIT 0（CLIPPY_OK） |
| workspace test | **1371 passed / 0 failed / 0 ignored，170 result 行，EXIT=0**（`/tmp/p19-full-test-local.log`） | **1371 passed / 0 failed / 0 ignored，170 result 行，TEST_EXIT=0** |

净增 43 测试：af-audit-runtime +28（89 集成 + 1 单测 + 3 compile_fail doctest，P18 为 65 集成）、af-spec +15（audit_hardening）。
缓存纪律（任务 §1.2）：fwq 同步后对 `af-audit-runtime`/`af-spec` 全部 `*.rs` 执行 `touch` 强制重编译，逐测试目标对账用例清单（audit_evidence 20、audit_hardening 15、各 audit-runtime 二进制计数与本地完全一致）。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（未授权恢复）；③ 受监管正式 Gate 不可标记，BLOCKED。

## P. Readiness（实测）

`RATIFIED_DECISIONS=0`、`FIELD_CLOSED=0`、`MACHINE_REGISTERED=0`、`CONFORMANCE_FROZEN=0`；
允许声称仅限 AUDIT_API_ISOLATION_VERIFIED / PRIMARY_EVIDENCE_RESOLUTION_MODEL_VERIFIED /
ACTION_CRASH_SAFETY_MODEL_VERIFIED / TEST_REFERENCE_HEAD_VERIFIED / AUDIT_AUTHORITY_BOUNDARY_TESTED；
DURABLE_AUDIT_NOT_VERIFIED 保持；`RELEASE_READINESS=RELEASE_BLOCKED`；P3 publishable 三 blocker 原样。

## Q. 架构不变量

Audit 不替代 Journal/Grant/Policy/Primary Evidence；Incident 不变成 Workflow Failure；测试接口不泄漏 release；
正式协议（22 event/11 command/13 opcode/5 decision/14 domain/775 ABI/74 SpecificationId/531 规则）不变；
P3 发布门、P10 release gate、P17 补丁 applied=false 与 WIRE_LOCATION_UNDECIDED、P18 投影全部保持；HEAD 不变、零 Commit/Push/Merge。

## R. 风险与阻断

Production Durable Recorder、RunAdmissionRecord、跨进程 Evidence Authority Store、Real External Effect Executor、
Cryptographic Trusted Head、External Anchor、Legal Hold 正式 Schema、Audit Record AFIDL、Incident Wire Schema 均缺失；
P17 PATCH_PARTIAL/WIRE_LOCATION_UNDECIDED/CC17-05/Edge Identity 三缺源/隔离因果保持；
C-4、NAMING-1、P3 blocker、TODO-RETRIEVE-001..004、TODO-ARTIFACT-006、guardian/cgroup 保留。

## S. 下一阶段输入

可申请正式授权审查：① Audit Record Shape/Stream Identity AFIDL；② Audit Digest Domain 增设及兼容成本；
③ Trusted Head 密码学信任根与 Segment Seal 权威；④ Pre-action Durable Backend 准入；
⑤ Incident 机器状态正式对应；⑥ Legal Hold Authority Schema；⑦ Durable Backend 前置设计与 Authority Store 跨进程方案。
每项状态在机器投影可追踪；未授权前不进入 P20。

**P19 在此停止。未经单独授权不 Commit/Push/Merge、不接入 Durable Backend、不执行真实高权限动作、不接入 Signing/Anchor Service、
不写 RATIFIED、不分配 AFIDL/ABI、不改正式 Registry/Domain、不更新 Golden、不重物化 Analysis8、不进入 P20。**
