# P12 — Plan/Journal 字段级规范闭包、独立 Oracle 实证与注册前置审查

> **文档编号**：AF-PHASE-P12-REPORT@1
> **日期**：2026-11-05
> **范围**：字段证据等级与闭包评估器、Plan/Journal 字段闭包、可执行独立 Oracle、
> 漂移检测、注册前置审查、P10 发布门集成。**不执行正式注册、ABI 编号或 Golden Freeze。**
> 全部新制品 `INTERNAL / NON-NORMATIVE / NOT A REGISTRATION SURFACE`。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同 |
| P12 起点（两机实测一致） | 183 porcelain（167 untracked + 16 tracked），996 测试基线 999 passed/0/0，146 result 行 | 同 |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

P12 新增/修改（无 Cargo.toml/lock 变更，无新 crate，全部落在 af-spec/af-compiler 既有依赖面）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_closure.rs` | 新增：证据五等级、C01–C15 闭包条件、四闭包状态、15 envelope + 4 plan 材料 + 22 事件记录、Digest Material Manifest×2、AM-1..AM-8 权威矩阵、FCV-001..014、JSON 投影 |
| `af-spec/src/runtime_oracle.rs` | 扩展：三层可执行 Runner（FrozenStatic/DraftStructural/RuntimeWire）、60 verdict、ODV-001..009 漂移检测、篡改/provenance 失败路径 |
| `af-spec/src/runtime_registration.rs` | 新增：RRV-001..006、76/9 需求重算、13 原语复用映射、注册请求投影 |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：注册三模块；新增 `field-closure` / `field-closure export {closure,registration}` 子命令，既有子命令行为不变 |
| `af-spec/tests/field_closure.rs` | 新增：38 个正/负/篡改/漂移测试，负例全部断言稳定 code |
| `af-compiler/tests/compiler_pipeline.rs` | 追加：6 个 `p12_*` 双向变异测试（复用既有 Env 夹具） |
| `drafts/runtime-plan-journal/{field-closure,registration-request}.draft.json` + 两份 md | 新增：字节级钉死的投影与人类文档 |
| spec-coverage §16、P10/P11 文档 | 增补（历史阻断状态未静默改写） |

终态聚合 hash 不入正文（自引用纪律），见交付消息与两机实测。

## B. Normative Source 审计

- 证据等级严格区分：SOURCE_EXPLICIT（规范直引，如 event_type 的 22 族封闭、journal_seq 的
  per-Run 序）、SOURCE_DERIVED（带推导前提，如 event_key/execution_epoch/payload）、
  IMPLEMENTATION_OBSERVED（仅 Rust 类型证据）、UNSPECIFIED（logical_time/committed_at，
  规范时间语义空白）、CONFLICTED（本轮字段层无；NAMING-1 保留在事件名层）。
- 未发现冻结 Normative Artifact 之间的真正矛盾，无 `SPECIFICATION_RELEASE_INCONSISTENCY`；
  P10/P11 的 14/15 字段差异已在 P11 定性为文档缺陷，本轮以 15 字段闭包表机器确认。
- RATIFIED 依据沿用既有 Decision Register（如 OQ-10 HashV1 公式），未把早期示例提升为机器规则。

## C. PlanCore / LockGraph

- 闭包：4 个 digest 材料字段全部 FIELD_PARTIAL——domain（plan-core/lock-graph）与
  inclusion 已确认（C11），但 C10 CanonicalEncoding 因 edition tag 为实现 DRAFT 而 BLOCKED。
- Digest Material Manifest 机器化：确定序组件、9 类排除对象、`canonical_shape_frozen=false`、
  `golden_eligible=false`；无新 domain，domain 用途未改。
- 双向变异（6 测试）：同输入重编译双 digest 不变；改 AWAIT correlation 则 plan identity 变化且
  locked rebuild 失败；同字节跨 domain 摘要不同；PlanCore 公开面无 SourceMap/Worker/Region/Credential。
- P3 发布门：`publishable()` 零修改，三 blocker token 序列被测试冻结；FIELD_CLOSED 证据不打开门。

## D. Journal Envelope

- 15 字段逐字段权威分类（Candidate/Canonical/Platform/Replay/Digest 五类）与 15 条件 verdict，
  见 field-closure 投影；EventId/EventKey/JournalSeq 三身份不合并（FCV-013/DCV-013），
  run_id/execution_epoch 共享 RunEpochBinding 为合法双绑定。
- logical_time/committed_at 证据 UNSPECIFIED 且 FIELD_BLOCKED：字段按 v6 保留不删除，
  但无规范时间语义前不参与任何 wire 声称。
- Candidate 边界：AM-1..AM-8 矩阵把 8 类伪造映射到 DCV-012/DCV-001/结构不可能/既有
  DurabilityError；candidate 类型本身无法携带 writer fence（AM-5 结构性）。
- payload_digest/dedupe_digest 维持内部 SHA-256 定性，journal-event-payload domain
  “已登记未消费”状态由 RCV/FCV 双重钉死，禁止把内部材料当正式 HashV1。

## E. 22 Event Payload

- 逐事件闭包表与 P11 草案机器对账（事件名/位置/已知字段数一致，漂移即 FCV-013）：
  5 个 unit/薄事件 FIELD_BLOCKED（含 MigrationApplied，schema MISSING），17 个 FIELD_PARTIAL；
  39 参考字段全部 REFERENCE_TYPE_ONLY，CC-12 阻止 NORMATIVE_TYPE_KNOWN 声称。
- NAMING-1 七别名保持未授权；ACK/Heartbeat/Progress/WaitMatched/TimerScheduled 入 journal
  的路径在名称封闭层即被拒；五决策经 DECISION_EVENT_MAP 对齐（CC-7）。
- §6.3 安全负例均有既有 P6–P8 测试或本轮 AM/CC 规则对应，字段来源不足处保持 BLOCKED，
  未借 P4 fixture 定义正式 payload ABI。

## F. Oracle（独立实证）

| 层 | 数据来源（独立性） | 执行 | verdict |
|---|---|---|---|
| FROZEN_STATIC | Python `tools/gen-conformance.py` 生成的 hash-v1-golden/domain-separation/negative（corpus note 禁止被测器重生成） | Rust `af_core::hash_v1`/`DigestRef` 重算比对 | 38 全 pass（9 golden + 14 domain 互异 + 15 negative 拒绝） |
| DRAFT_STRUCTURAL | v6/SPEC 条文与冻结词汇推导的 21 个 P11 case | 负例稳定 code 扫描、不变量实跑、静态事实核验、marker 篡改 | 20 全 pass |
| RUNTIME_WIRE | 2 个 EXACT_DRAFT | 断言 freeze-ineligible（无 expected bytes） | 2 条不合格标记，不计 frozen exact |

- 篡改实证：temp 副本改 expected 摘要 → verdict 失败；删 provenance note → OCV-005。
- 漂移检测 ODV-001..009 对字段集/类型/requiredness/变体/规范序/domain/身份/golden 伪造/
  reference-as-normative 九类全部有负例；相同 bundle 零漂移。
- 跨实现边界诚实标注：仅 HashV1 静态层有双实现证据；runtime wire 无 oracle，状态 UNVERIFIED。

## G. Compatibility / Registration

- 需求重算与 P11 基线一致：journal 76（15+22+39）、plan 9，RRV-002 守漂移；所有 demand 行
  `numbering_ready=false`，19 个字段记录在 C03/C10/C11 核心条件上 BLOCKED（RRV-006）。
- 复用映射：13 个 AFIDL 原语可复用（bool/uint/string/option/list/bytes 等），
  ComputationOccurrence/TerminalOutcome/EffectReceiptState/LockGraph edge 等必须新建 record/variant。
- 影响链：registry/staging（C-4 同批）/portable golden/runtime golden（GOLDEN_FREEZE 前置）/
  Upcaster（TODO-ARTIFACT-006）；本轮对这些制品修改数为 0，仅产出审查材料与安全顺序建议。

## H. Readiness

`spec-check field-closure` 实测：FCV 错误 0、RRV 错误 0、Oracle 60/60 pass、
投影字节同步、P10 聚合 **RELEASE_BLOCKED**、MACHINE_REGISTERED=0。
七条 fail-closed 条件（无 AFIDL/无 golden/无兼容证据/P3 受阻/C-4 未解/NAMING-1 未核准/
无 durable backend）全部仍成立；FIELD_CLOSED 计数为 0 且与正式成熟度严格解耦。

## I. 测试 Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | EXIT 0 | EXIT 0（FMT_OK） |
| `spec-check check` | EXIT 0：74/531/775/17/0 | EXIT 0，输出一致（`/tmp/p12-fwq-check.log`） |
| `spec-check runtime-contracts` / `runtime-drafts` | EXIT 0，P10/P11 结论不变 | EXIT 0（`/tmp/p12-fwq-runtime-*.log`） |
| `spec-check field-closure` | EXIT 0：0 FCV/0 RRV/60 oracle/76·9 需求/RELEASE_BLOCKED | EXIT 0，输出一致（`/tmp/p12-fwq-field-closure.log`） |
| workspace clippy `-D warnings` | EXIT 0 | EXIT 0（`/tmp/p12-fwq-clippy.log`） |
| workspace test | **1043 passed / 0 failed / 0 ignored，147 result 行，EXIT=0**（`/tmp/p12-full-test-local.log`） | **1043 passed / 0 failed / 0 ignored，147 result 行，EXIT=0**（`/tmp/p12-fwq-full-test.log`） |

af-spec 测试数：5 单元 + 10 abi + 3 spec-registry + 22 opcode + 4 repo_check + 40 runtime_contracts
+ 43 runtime_drafts + **38 field_closure** = 165；af-compiler 新增 6 个 p12 测试。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。

## J. 架构不变量

1. Plan 语义身份不受展示/物理字段污染（9 类排除 + 变异测试）。
2. Journal 仍是唯一 Workflow Semantic Truth；草案不引入第二状态源。
3. Candidate ≠ Fact（AM 矩阵 + DCV-012）。
4. EventId ≠ EventKey ≠ JournalSeq（三字段三角色）。
5. 未授权 alias 不入 wire（NAMING-1 七对全 false）。
6. 未新增 digest domain（14 个原样），内部 sha2/HashV1 界限由 FCV/RRV 维持。
7. 冻结 ABI（775）未改、编号未分配。
8. P3/P10 发布门未绕过（publishable 零修改，聚合 RELEASE_BLOCKED）。
9. 无 runtime golden 伪冻结（EXACT_DRAFT 无 expected bytes，golden_eligible=false）。
10. 无第二套机器权威：全部能力在 af-spec 既有模块族内，复用 fs/model/opcodes/error。

## K. 风险与阻断

- 未闭合字段：C10 CanonicalEncoding/C11 DigestInclusion 对全部草案字段 BLOCKED；
  logical_time/committed_at 证据 UNSPECIFIED。
- 规范冲突：NAMING-1 仍开放；无新增 SPECIFICATION_RELEASE_INCONSISTENCY。
- 独立 Oracle：runtime wire 层完全缺失，38 个静态 verdict 不覆盖运行时 payload。
- 正式编号授权（AFIDL_NUMBERING）、C-4 staging 重物化、GOLDEN_FREEZE、
  Production Durable Backend、Production Reducer、Run Admission、
  TODO-RETRIEVE-001..004、guardian/cgroup 全部维持。

## L. 下一阶段输入（依赖序）

| 候选 | 分类 |
|---|---|
| 扩展闭包评估器/新字段记录/只读投影与负例（P12 同类工作） | **READY** |
| journal/plan payload 的 canonical ACE1 bytes 定义（无 golden 不编号原则的前置） | **APPROVAL_REQUIRED**（规范裁定） |
| 两家族 AFIDL 物化（76/9 编号） | **APPROVAL_REQUIRED**（AFIDL_NUMBERING） |
| C-4 解除：Analysis8 + portable golden 同批重物化 | **APPROVAL_REQUIRED**（STAGING_REMATERIALIZATION） |
| runtime golden 冻结（独立 oracle 建成后） | **APPROVAL_REQUIRED**（GOLDEN_FREEZE） |
| durable backend / production reducer / Run Admission / 分布式 lease | **BLOCKED** |

**P12 在此停止。未授权不执行 Commit/Push/Merge、正式 AFIDL/ABI 注册、staging 刷新、
Golden 冻结或真实外部连接，不自行进入 P13。**
