# P14 — Normative Decision Adjudication Preflight / Canonical Contract Freeze Candidate / Compatibility Proof

> **文档编号**：AF-PHASE-P14-REPORT@1
> **日期**：2026-11-05
> **范围**：ND-01..ND-12 状态审计、机器可执行候选比较、身份/去重安全反例、
> 审批依赖图、候选级兼容性证明、可独立审批包。
> **定位**：不写入 RATIFIED、不分配编号、不冻结 Golden、不解除任何发布门；
> 成功标准是决策可审查性与验证证据，而非新增已批准规范。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同 |
| P14 起点（两机实测一致） | 202 porcelain（186 untracked + 16 tracked），聚合 `091c2f8fbb3a01ee50972a4adcdff036`，1076 passed/0/0，148 result 行 | 同 |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

P14 新增/修改（无 Cargo.toml/lock 变更，无新 crate，无新依赖）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_adjudication.rs` | 新增（4474 行）：六权威等级、七态 review 状态机、22 候选 11 轴剖面、语义比较引擎、G1..G7 审查门禁、CE-01..CE-10、可执行反例函数、ND-10 domain 分析、依赖图、22 条兼容性评估、AP-01..AP-06、ADV-001..015、独立 Oracle Runner |
| `tools/decision-review-oracle.py` | 新增：独立 Python（stdlib only）反例生成器，12 case + 2 HashV1 前缀探针 |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：注册模块；新增 `decision-review [export comparison\|packets\|dependency\|counterexamples]` |
| `af-spec/tests/decision_review.rs` | 新增：48 个正/负/篡改测试，覆盖全部 15 个 ADV 码 |
| `drafts/runtime-decision-review/*` | 新增：4 份字节钉死投影 + README（3 份 Rust 导出 + 1 份 Python 语料） |
| approval-packets.md、candidate-compatibility-proof.md、coverage §18 | 新增/增补 |
| `phase-spec-p13-…report.md` | 订正：§N 表 ND-08 错误分类（不改状态字符串） |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. P13 Decision Audit

- 十二项 ND 全部建立 `status_audit` 行：draft JSON 状态、P13 报告 §N 状态、协调状态、
  discrepancy 标志与 resolution_note 机器对齐（ADV-005）。
- **ND-08 差异处理（任务 §3.1）**：P13 报告 §N 将 ND-08 列入 READY_FOR_NORMATIVE_REVIEW，
  而嵌入 dossier 与 draft JSON 均为 BLOCKED_MISSING_SOURCE。核对规范来源后确认：无权威来源
  裁定 `committed_at` 的语义边界，运营元数据候选仅为建议。协调结果**保持
  BLOCKED_MISSING_SOURCE**，并订正 P13 报告 §N（新增显式订正说明），未通过修改状态字符串
  掩盖缺口。审计表中 discrepancy=true 的行仅 ND-08 一条。
- **ND-10 安全性分析（任务 §3.2，六问机器化）**：① 同 domain 复用存在类型混淆风险；
  ② 前缀编码目前无无歧义语法（CE-06 实证朴素拼接碰撞）；③ 不同语义对象可映射到同一拼接材料；
  ④ 14-domain 注册表未登记 dedupe 用途，复用属用途扩展需裁定；⑤ 独立 domain 是冻结表变更的
  重授权事件；⑥ 两条路径都必须正式裁定。结论：ND-10 保持 OPEN，三候选全部保留，
  不因 domain 数量冻结而自动复用。
- **状态迁移机（任务 §3.3）**：`OPEN → REVIEWABLE → RECOMMENDED_FOR_APPROVAL → RATIFIED`
  合法边与 BLOCKED_MISSING_SOURCE/BLOCKED_CONFLICT/APPROVAL_REQUIRED 内部态全部机器化；
  RATIFIED 仅能从审批态携外部证据进入，本仓库无产生该证据的代码路径（ADV-004 守卫）。
- 实测 review 状态：ND-11 REVIEWABLE；ND-01/02/03/06/09/12 APPROVAL_REQUIRED；
  ND-04/05/07/08 BLOCKED_MISSING_SOURCE；ND-10 OPEN。零 RATIFIED。

## C. Plan Review（ND-01 / ND-02）

- **ND-01**：C-A（edition-tag `af-compiler/plan-core-payload@1`）vs C-B（编号 ACE1 record）。
  比较引擎在 8 个轴检出语义差异（record shape、field type、ordering、version encoding、
  replay、upcaster、unknown-field 等）；四语义组件（semantics_version、semantic-ir closure、
  lock-graph digest、component pins）参与身份材料，SourceMap/BuildReport/Worker/Region/
  CredentialLease 经九类排除清单与 G2 门禁保持排除（CE-09 测试）。
- **ND-02 重复边关键判定**：审计 P3 源码确认——`LockGraph::build` 对依赖仅排序**不去重**
  （`lockgraph.rs`），而 PlanCore 闭包 BFS 后 `sort + dedup_by` 归一化（`plan.rs:665`）。
  `duplicate_edge_policy_outcomes` 对同一重复依赖给出三种可观察结果：reject 不产出 digest、
  normalize 后 2 条、preserve 为 3 条且字节不同（DR-EDGE-01 独立 Python 期望一致）。
  因此“拒绝”与“归一化”是**不同可观察语义**，P3 代码在批准前不做迎合性修改。
- 两候选的 exact bytes 均标记 NOT_EXECUTABLE_MISSING_SCHEMA，逐项列出缺失的 field_no/
  容器编号，无伪造编号路径。
- 兼容性影响与“批准前不得修改的运行时代码清单”：`af-compiler/src/{plan,lockgraph}.rs`、
  `af-durability` journal 编码路径在 AFIDL_NUMBERING 授权前保持冻结行为。

## D. Journal Review（ND-03 / ND-09 / ND-11）

- **ND-03**：单 15 字段 record（C-A）vs candidate/envelope 双类型（C-B，建议）。剖面差异
  集中在 record shape；15 字段零丢失由 P11/P12 既有测试与投影继续保证；candidate 不得携带
  event_id/journal_seq/logical_time/committed_at 由 `verify_candidate_material_boundary`
  （ADV-008）与 AM-1..AM-8 双重守卫（CE-03）。内部 candidate struct 不自动成为 AFIDL。
- **ND-09**：唯一候选 `HashV1(journal-event-payload, ACE1(payload))`；正式化前置八项
  （schema/version/variant/requiredness/field type/ordering/domain/canonical encoding）
  缺一即 BLOCKED，禁止回退 P5 内部裸 SHA-256；`formal_encoding_readiness("ND-09")`
  实测 ADV-007（硬等 ND-04）。
- **ND-11**：u32 fail-closed 是唯一且证据最完整候选，状态 REVIEWABLE；版本作用域
  （envelope/payload-type/family）仍未裁定，`experimental-draft/1` 不会静默成为 wire @1
  （EPV-005/DR-VER-01）；阻断边 ND-11→ND-03 禁止其单独先批。

## E. Identity / Dedupe Review（ND-05 / ND-06 / ND-10）

- **ND-05 EventId**：内容寻址（C-A）vs 接受期不透明 id（C-B）在 6 个轴存在差异；
  EventId/EventKey/JournalSeq 三身份槽混用由 `identity_slot_guard` 拒绝（ADV-008，
  DR-ID-01/02）；无规范依据前不选择字节派生算法，状态保持 BLOCKED_MISSING_SOURCE。
- **ND-06 EventKey**：规范化 DedupeInput 材料（C-A）vs key record + 独立 domain（C-B）。
  三条关系全部可执行验证：same key+same material→DUPLICATE；same key+different→CONFLICT；
  different key→INDEPENDENTLY_EVALUATED（DR-DEDUP-01..03，独立 Python 期望）。
- **ND-10**：除 §B 的六问外，`naive_concat` 碰撞对 `(ab,c)/(a,bc)` 与 u64 BE 长度前缀
  tagged material 的无碰撞性形成正反证据；同域不同前缀的 HashV1 前缀探针两 digest 相异
  （DR-HASH-A/B，Python hashlib 独立期望）。朴素字符串拼接明确不被视为冻结的无歧义编码。

## F. Missing-source Review（ND-04 / ND-07 / ND-08 / ND-12）

- **ND-04**：六个安全关键事件（TaskAttemptStarted、EffectReceiptRecorded、ChildStarted、
  TaskAttemptLost、EffectReconciliationResolved、MigrationApplied）的七项审查维度
  （producer authority/target identity/required fields/EventKey/accepted-vs-candidate/
  replay 依赖/UNKNOWN 恢复）缺口在 EVENT_PAYLOAD_DRAFTS 的 blocker 与 missing 字段中保留；
  22 事件全集与 39 参考字段清单不缩减；禁止从 P4 fixture 反推正式字段。
- **ND-07/08 时间字段**：严格区分微秒 primitive 编码规则（v6 §24.1 已冻结）与业务时钟语义
  （未冻结）；ND-07 两候选以 ACE1_INT64_MICROS / ACE1_UINT64_COUNTER 剖面差异区分；
  两决策保持 BLOCKED_MISSING_SOURCE，任何提升触发 ADV-009；ND-08 硬等 ND-07。
- **ND-12**：七条 prose mapping 保持 `wire_alias_authorized=false`（ADV-010）；
  NORMATIVE_RETRIEVAL 与 TODO-ARTIFACT-006 为外部前置，packet 状态 EXTERNAL_GATE_REQUIRED。

## G. Independent Oracle

- 独立性：`tools/decision-review-oracle.py` 仅用 stdlib，独立实现 ACE1 原语编码、三规则
  dedupe 判定、concat/tagged 边界、edge 策略计数与 hashlib HashV1；不调用/不读取 Rust。
- 14 个 Rust verdict 全部通过：12 case（2 ace1 变异、3 dedupe、2 concat、2 identity、
  1 edge、2 ace1 负例）+ 2 个前缀 hash 探针；每个 case 携带完整 provenance，
  freeze_eligibility 全为 BLOCKED。
- 篡改实证（5 条负例测试）：expected 字节、dedupe 期望、hash 期望被改均失败；删除 marker、
  添加 GOLDEN_FROZEN、伪造 Rust 生成器、提升 freeze 资格均被 Runner 以 ADV-014 拒绝。
- 语料跨机独立重生成 md5 一致（见 §K）；P12 的 38 个 FROZEN_STATIC 与 P13 的 12 个 draft
  verdict 继续通过，三层 oracle 不混计。
- 无法编码为字节的候选（复合业务 schema）一律 NOT_EXECUTABLE_MISSING_SCHEMA 并列出具体
  缺失输入，无 placeholder/人造 field_no。

## H. Approval Dependency

- 六条阻断边：ND-11→ND-03、ND-09→ND-04、ND-05→ND-03、ND-06→ND-03、ND-10→ND-06、
  ND-08→ND-07；DFS 着色环检测为空，合成环可被 `detect_cycle` 检出（ADV-006 测试）。
- 人工批准不被计作机器依赖满足：AFIDL_NUMBERING/GOLDEN_FREEZE/NORMATIVE_RETRIEVAL/
  domain-registry-authorization/TODO-ARTIFACT-006 单列为外部 gate。
- 可拆分性六结论：ND-01/02 可组 Plan 批次（无互边，推荐合批）；ND-03/11 须同批或 ND-03 在先；
  ND-09 必等 ND-04；ND-10 必等 ND-06；ND-08 必等 ND-07；ND-12 外部 gate 优先。
- 六个 packet 对 12 个 ND 构成精确划分（每 ND 恰属一包）：AP-01/AP-02 REVIEWABLE，
  AP-03/AP-04 BLOCKED_ON_DECISION，AP-05 DEFERRED_MISSING_SOURCE，AP-06 EXTERNAL_GATE_REQUIRED。

## I. Compatibility

- 22 条候选级七分类评估：所有候选的 formal-wire/historical-recovery/published-ABI/golden
  四类当下变化均为 false（ADV-011 防夸大）；消费者事实四条（无 wire consumer、无 durable
  历史、仅内部夹具、冻结 corpus 不可覆盖）机器投影。
- Upcaster 仅出现 NOT_REQUIRED 与 FUTURE_COMPATIBILITY_EDGE 两态，无当下生产迁移负担；
  ND-09/ND-06-A 的未来版本化迁移义务与 12 行 DIGEST_MIGRATION_INVENTORY 一致，静默替换仍被
  既有测试阻断。
- 冻结制品（digest corpus、ACE1、14 domain、74/531/775 注册表、portable/P2 golden、staging）
  本轮修改数为 0。

## J. Readiness

`spec-check decision-review` 实测：ADV 错误 0、22 候选、11 比较、6 packet、oracle 14/14 pass、
三份 Rust 投影字节同步、P10 聚合 **RELEASE_BLOCKED**、MACHINE_REGISTERED=0、FIELD_CLOSED=0、
P3 publish gate 三 blocker 原样。任何 packet 的 REVIEWABLE 都不改变正式成熟度，
`ratified_decisions=0`、`ratified_packets=0`。

## K. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | EXIT 0（FMT_OK） | EXIT 0（FMT_OK，`/tmp/p14-fwq-validation.log`） |
| `spec-check check/runtime-contracts/runtime-drafts/field-closure/canonical-material` | 全 EXIT 0，P10–P13 结论不变 | 全 EXIT 0（`/tmp/p14-fwq-{check,runtime-contracts,runtime-drafts,field-closure,canonical-material}.log`） |
| `spec-check decision-review` | EXIT 0：0 ADV / 14 oracle / RELEASE_BLOCKED | EXIT 0，输出一致（`/tmp/p14-fwq-decision-review.log`） |
| Python `tools/decision-review-oracle.py` | 12 case 生成；跨机独立重生成 corpus md5 一致 | 独立重生成 md5 相同 |
| workspace clippy `-D warnings` | EXIT 0 | EXIT 0（CLIPPY_OK，`/tmp/p14-fwq-clippy.log`） |
| workspace test | **1124 passed / 0 failed / 0 ignored，149 result 行，EXIT=0**（`/tmp/p14-full-test-local-final.log`） | **1124 passed / 0 failed / 0 ignored，149 result 行，EXIT=0**（`/tmp/p14-fwq-full-test.log`，TEST_OK） |

af-spec 测试数：5+10+3+22+4+40+43+38+33+**48** = 246（较 P13 的 198 净增 48）。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。独立 Oracle 实际运行，draft 与正式 Conformance
显式区分。

## L. 架构不变量

无新增 Opcode/Event/Command/Decision/Digest Domain（仍 13/22/11/5/14）；无未授权
Registry/ABI/AFIDL 变化；无 Frozen Golden/Staging 修改；P3/P10 发布门未绕过；无第二套
codec（反例编码复用 `af_core::encode`/`hash_v1`）；全部新制品位于未注册 draft 区；
零 Commit/Push/Merge，HEAD 不变。

## M. 风险与阻断

C-4 staging 阻断、NAMING-1、P3 三 blocker、ND-04 failure 词汇/MigrationApplied 缺口、
ND-07/08 时间语义沉默、ND-10 前缀/domain 未裁定、Production Durable Backend、
Production Reducer、Run Admission、TODO-RETRIEVE-001..004、TODO-ARTIFACT-006、
guardian/cgroup、Runtime Wire Oracle 缺失。

## N. 人工审批请求（逐 Packet，不替用户批准）

| Packet | 可批准的候选 | 建议 | 必须延期 | 批准后允许的下一步 | 是否足以支持正式编号 | 另需授权 |
|---|---|---|---|---|---|---|
| AP-01 | ND-01/C-B、ND-02/C-B（备选 C-A） | 批准 C-B 组合 | 重复边规则随批确认 | 编号 plan/edge record、exact bytes、独立复核 | 是（仅本批次 field_no） | GOLDEN_FREEZE 另行申请 |
| AP-02 | ND-03/C-B、ND-11/C-A（备选 ND-03/C-A） | 批准双类型 + u32 | 版本作用域文字需同批写明 | 编号两 record 与版本字段 | 是（envelope/版本字段） | 兼容边、Golden 另行 |
| AP-03 | ND-06 可先裁；ND-10 不可同批关闭 | 先 ND-06 后 ND-10 | ND-10 前缀语法或专用 domain 裁定 | key record 编号 | 部分（不含 ND-10） | domain 用途扩展或第 15 domain 重授权 |
| AP-04 | 无（ND-09 唯一候选被 ND-04 阻断） | 暂不批准 | 等 AP-05/ND-04 解锁 | 解锁后建版本化 Upcaster | 否 | 兼容边 + Upcaster 制品 |
| AP-05 | 无 | 仅作为缺源证据包 | 全部四项决策 | 来源补齐后重跑 G1..G7 | 否 | NORMATIVE_REVIEW |
| AP-06 | ND-12/C-A 维持现状 | 确认 mapping-only | alias 路径 | 无机器变更 | 否 | NORMATIVE_RETRIEVAL + COMPATIBILITY |

## O. 下一阶段输入（按依赖排序）

- **APPROVAL_REQUIRED**：AP-01（ND-01/02）、AP-02（ND-03/11）——证据最完整、可独立批准；
- **BLOCKED_MISSING_SOURCE**：AP-05（ND-04/05/07/08），解锁条件已逐项机器化；
- **READY_FOR_REVIEW（部分）**：ND-06（AP-03 内可先裁）；
- **READY_FOR_IMPLEMENTATION_AFTER_APPROVAL**：比较引擎/反例机制仅可在授权后的 AFIDL
  框架内复用；全部 draft 反例字节与 UNDECIDED 单元仍为 EXPERIMENTAL。

**P14 在此停止。未授权不执行 Commit/Push/Merge、RATIFIED 写入、正式 AFIDL/ABI 分配、
Registry 修改、Analysis8 重物化、portable golden 更新、Runtime Golden 冻结或进入 P15。**
