# P13 — Canonical Payload Encoding Preflight / Identity-Digest Closure / Normative Decision Dossier

> **文档编号**：AF-PHASE-P13-REPORT@1
> **日期**：2026-11-05
> **范围**：C10/C11 阻断细分、Plan/Journal 候选 canonical material、可执行实验编码、
> 独立 Python/Rust 跨实现比对、ND-01..ND-12 决策包、编号/Golden 依赖 DAG。
> **定位**：不裁定未冻结字节格式；多候选问题保留选择；无正式注册、无 Golden Freeze、无发布门变更。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同 |
| P13 起点（两机实测一致） | 191 porcelain（175 untracked + 16 tracked），1043 passed/0/0，147 result 行 | 同 |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

P13 新增/修改（无 Cargo.toml/lock 变更，无新 crate）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_preflight.rs` | 新增：C10 八子问题/C11 七子问题、15 字段参与矩阵、EPV-001..010、实验编码器（ACE1 原语）、跨实现 Oracle Runner |
| `af-spec/src/runtime_decisions.rs` | 新增：ND-01..ND-12、候选/影响/授权、十阶段依赖 DAG、NDV-001..006 |
| `tools/draft-canonical-oracle.py` | 新增：独立 Python（stdlib only）draft 编码 oracle，生成 9 case + 3 domain probe |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：注册模块；新增 `canonical-material` / `canonical-material export {preflight,decisions}` |
| `af-spec/tests/canonical_material.rs` | 新增：33 个正/负/篡改/决策测试 |
| `drafts/runtime-canonical-material/*` | 新增：3 个字节级钉死投影 + README |
| decisions-required.md、canonical-material-preflight.md、impact 附录、coverage §17 | 新增/增补 |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. C10/C11 Breakdown

- C10 拆 8 子问题（C10-01..08：MachineType/RecordShape/VariantTagCase/OptionalNullMissing/
  CollectionOrdering/CanonicalByteEncoding/VersionTag/UnknownFieldPolicy）；C11 拆 7 子问题
  （C11-01..07：Participation/MaterialOrdering/Domain/IdentityDerivation/DerivedIdNamespace/
  PayloadVsDedupeMaterial/SemanticVsOperationalBoundary）。
- 15 个 envelope 字段逐条记录子问题 verdict 与 reason；实现观察不使任何阻断转为 CONFIRMED。
- 可解决项：C11-03（event_type 等已有 domain 的字段）、C10-08（未知字段 fail-closed 已在 P5 实现）；
  不可在本轮解决：C10-06（canonical bytes）与大部分 C11-01/04，依赖 ND-01..ND-12 裁定与 AFIDL 编号。
- P12 的 FIELD_CLOSED=0 / PARTIAL=17 / BLOCKED=24 结论保持，未被实验编码推翻。

## C. PlanCore / LockGraph

- 审计 P3 Payload Builder：edition tag、`\0` 分隔、u64 BE count 前缀、DigestRef 三元组（alg/domain/hex）、
  空集合、排序规则均逐项区分“冻结规则要求”与“P3 实现目前如此”（见 preflight 投影与 ND-01/ND-02）。
- 候选材料 manifest 语义由 DIGEST_MATERIAL_MANIFESTS（P12）继承：4 语义输入、9 类排除对象、
  两 domain 不互换；P12 的六个 `p12_*` 变异测试继续覆盖语义保持/语义改变双向行为，本轮未发现需要新增的缺口
  （版本变化走 fail-closed、缺 pin 走阻断、重复边由 LockGraph 确定性排序吸收，均在既有测试中）。
- 实验编码仅在 ACE1 原语 record 层面证明跨实现可行，不追认 edition-tag 布局为规范。

## D. Journal

- 三独立编码对象（External Candidate / Committed Envelope / Event Payload Canonical Material）
  在 EPV-010 与 AM-1..AM-8 下机器分离；15 字段无丢失，7 轴参与矩阵全部有值或显式 UNDECIDED。
- EventId/EventKey/JournalSeq 三身份独立（RCV/FCV/EPV 三层守卫）；logical_time/committed_at
  在 PAYLOAD_DIGEST 轴保持 UNDECIDED，无依据不自动确定（ND-07/ND-08）。
- payload_digest/dedupe_digest 的材料分离（C11-06）与 domain 归属（ND-09/ND-10）保持开放；
  22 payload 名称封闭、39 参考字段不被当作最终全集。

## E. Draft Encoding（可执行实验范围）

- 成功范围：bool/int32/uint32/int64/uint64/string/bytes 原语组成的 record；canonical 排序、
  NFC、数字 canonical text、base64url、重复字段/未知版本/非原语 shape/leading-zero 全部可执行拒绝。
- 阻断范围：全部业务 payload（ComputationOccurrence 等复合类型、22 事件 record、完整 envelope）
  返回 DRAFT_ENCODING_BLOCKED（EPV-003/006/009），无 placeholder 填充路径。
- 实验输出标记四连（EXPERIMENTAL_BYTES/NOT_NORMATIVE/NOT_WIRE/NOT_GOLDEN），字节仅存 draft 区。

## F. Independent Oracle

- 独立性：Python 生成器仅用 stdlib，独立实现 ACE1 原语编码与 hashlib HashV1，不调用/不读取 Rust；
  每个 vector 带完整 provenance（input/shape version/ACE1 source/shape source/generator/version/
  expected/error/reviewer/freeze eligibility）。
- 双向执行：Independent Expected → Rust Actual（12 verdict 全 pass，含 5 正 4 负 3 domain probe）；
  Rust Actual 的独立验证由冻结 corpus 与非自生成 provenance 守卫保证（非同一函数两次输出比较）。
- 篡改注入：expected 字节、字段顺序（重排后 canonical 仍一致证明排序规则）、schema version、
  digest domain、provenance marker、generator 身份均有稳定失败类别（EPV-005/007/009）。
- 冻结资格：全部 case freeze_eligibility=BLOCKED；P12 的 38 个 FROZEN_STATIC verdict 继续通过，
  两层 oracle 不混计。

## G. Normative Decisions

12 项 ND 全部带规范来源、冻结约束、开放问题、候选差异、字节/digest/replay/compat 影响、关联测试与
授权类型；`recommendation_ratified=false`。多候选保留（如 ND-05/ND-06/ND-10），未自行消除选择。
依赖 DAG 十阶段无环（NDV-005），“先 Golden 后编号”悖论由“结构 expected（阶段3）先于编号（阶段4/5），
exact bytes（阶段6）后于编号”的顺序解除。

## H. Numbering / Golden / Registration

- 76/9 需求基准保持并明确为候选规模而非分配结果；39 参考字段非最终全集，Shape 冻结后须重算。
- 审批顺序建议：canonical bytes 定义 → 结构 expected → AFIDL_NUMBERING → exact bytes → 独立复核
  → GOLDEN_FREEZE → C-4 同批 staging/portable → release；C-4 与 NAMING-1 仍为硬前置。
- registry（74/531/775）、14 domain、staging、portable/ opcode golden 本轮修改数为 0。

## I. Compatibility

十类潜在变化按六分类词汇标注（impact 附录），全部为潜在影响、零实际迁移；internal_sha2→HashV1、
edition tag 替换、alias 入 wire 均要求 Upcaster（TODO-ARTIFACT-006 未关闭），无语义变化被称为内部重构。

## J. Readiness

`spec-check canonical-material` 实测：preflight 0 error、decision 0 error、oracle 12/12 pass、
两投影字节同步、P10 聚合 **RELEASE_BLOCKED**、MACHINE_REGISTERED=0。实验成功不改变任何正式成熟度。

## K. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | EXIT 0 | EXIT 0（FMT_OK） |
| `spec-check check/runtime-contracts/runtime-drafts/field-closure` | 全 EXIT 0，P10–P12 结论不变 | 全 EXIT 0（`/tmp/p13-fwq-*.log`） |
| `spec-check canonical-material` | EXIT 0：0 EPV/0 NDV/12 oracle/RELEASE_BLOCKED | EXIT 0，输出一致 |
| Python `tools/draft-canonical-oracle.py` | 9 cases 生成，跨机 corpus md5 一致 | 独立重生成，md5 相同 |
| workspace clippy `-D warnings` | EXIT 0 | EXIT 0（`/tmp/p13-fwq-clippy.log`） |
| workspace test | **1076 passed / 0 failed / 0 ignored，148 result 行，EXIT=0**（`/tmp/p13-full-test-local.log`） | **1076 passed / 0 failed / 0 ignored，148 result 行，EXIT=0**（`/tmp/p13-fwq-full-test.log`） |

af-spec 测试数：5+10+3+22+4+40+43+38+**33** = 198（较 P12 的 165 净增 33）。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。独立 Oracle 实际运行，实验编码与正式 Conformance 显式区分。

## L. 架构不变量

无新增 Opcode/Event/Command/Decision/Digest Domain；无未授权 Registry/ABI 变化；无 Frozen Golden 修改；
P3/P10 发布门未绕过；无第二套 codec（实验器复用 af_core::encode）；草案全部位于未注册区。

## M. 风险与阻断

C-4 staging 阻断、NAMING-1、P3 三 blocker、ND-04/05/07/08 的规范沉默、Production Durable Backend、
Production Reducer、Run Admission、TODO-RETRIEVE-001..004、guardian/cgroup、Runtime Wire Oracle 缺失。

## N. 下一阶段输入（推荐最小审批批次）

| 分类 | 项目 |
|---|---|
| READY_FOR_NORMATIVE_REVIEW | ND-11（版本 u32 fail-closed，证据最完整） |
| APPROVAL_REQUIRED | ND-01/ND-02/ND-03（AFIDL_NUMBERING 批次）、ND-09（兼容边）、ND-12（先 NORMATIVE_RETRIEVAL） |
| BLOCKED_MISSING_SOURCE | ND-04（failure 词汇/MigrationApplied）、ND-05、ND-07、**ND-08（P14 审计订正：draft 投影一直为 BLOCKED_MISSING_SOURCE；本表 P13 初版误列于 READY 行，committed_at 语义边界无权威来源，运营元数据仅为建议候选，见 P14 status_audit ND-08 discrepancy）** |
| READY_FOR_IMPLEMENTATION | 实验编码器对原语 record 的机制（仅在授权后的 AFIDL 框架内复用） |
| STILL_EXPERIMENTAL | 全部 draft-encoding-oracle 字节、参与矩阵 UNDECIDED 单元 |

**P13 在此停止。未授权不执行 Commit/Push/Merge、正式 AFIDL/ABI 修改、Analysis8 重物化、
portable golden 更新、Runtime Golden 冻结或真实外部连接，不自行进入 P14。**
