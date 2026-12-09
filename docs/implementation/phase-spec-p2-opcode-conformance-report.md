# P2 开发报告 — 13 Opcode Normative Specification 与 Conformance 基础实现

> **阶段**：P2（任务书：以整合版 SPEC 与 v6 冻结规范为依据，产出 13 Opcode
> 的机器可读 Normative Sheets、af-spec 校验能力增量、三层 Conformance 资料
> 与正反向自动测试）。
> **日期**：2026-10-25。
> **边界**：本报告只覆盖 P2。未实现 Production Journal/Reducer/Durable
> Runtime；未修改 13 Opcode 运行语义；未进入 P3。未提交、未 push、未合并。

## A. 环境与 Git 状态

| 项目 | 值 |
|---|---|
| 分支 | `linux/linux-primary-migration`（本地镜像与 fwq 一致） |
| HEAD | `af141ea`（未产生新 commit） |
| P1 成果保留 | P1 的 8 个未提交文件经 md5 核对与 fwq 逐字节一致，全部保留；P2 在其上追加，未覆盖 |
| 工作区状态（结束时） | 20 个未提交文件 = P1 的 8 + P2 的 12（§C）；其中 spec/ 侧只有 suites.json 被修改（+2 suites），registry 三文件已还原为 HEAD |
| 工具链 | fwq cargo/rustc 1.91.1（正式 gate）；本地 1.96.1（预检迭代） |
| 主机限制 | 与 P1 相同：cgroup/guardian 适配层在 fwq 缺失（`../venvs`/`../cache`/`../build` 不存在），本轮未自行恢复、未用 sudo；正式 gate 以政策白名单同参数直接执行（`--locked --offline -j 1`、`RUST_TEST_THREADS=2`、`CARGO_NET_OFFLINE=true`） |
| 资源 | fwq 32 核 / 31 GiB / 磁盘空闲 48 GiB（≥ 政策下限 20 GiB）；未放宽任何检查 |

## B. 规范覆盖

**已核对的来源（按任务 §2 优先级顺序）**

1. 仓库已冻结机器制品：`spec/registry/abi-numbers.json` 的
   `agentflow.semantic.ir@1` `ComputationBody` variant_case 1..13（AFIDL 权威
   链，af-ir conformance 测试已对 enum 做 drift 检查）；`spec/tables/`
   封闭表；spec-check 覆盖不变量。
2. 整合版 SPEC §2.3（13 opcode 固定集）、§3（运行时分层）。
3. v6 冻结规范：§22.4（逐 opcode 控制语义）、§22.5（Journal 事件族 + 决策
   事件名）、§22.8（Live Turn / 扩展顺序 / quiescence）、§22.9（Task/Worker/
   Started Barrier）、§22.10（Effect/Receipt/UNKNOWN）、§24.2、§24.10
   （11 个 Runtime Command）、§24.11（durable acceptance/tombstone）、
   §24.12（Started Barrier）、§24.21（Normative Sheet 结构 + 五类 Internal
   Decision + forward latched ≠ terminal）、§24.22（EXACT/INVARIANT/
   STATISTICAL 与 Oracle 规则）。
4. 既有实现（af-ir 模型、af-spec 校验器）与冻结 corpus。

**13 个 Opcode 的逐项状态**：全部 13 个 opcode 的 Normative Sheet 均已产出
（14 个 section/opcode），静态校验全部通过；语义约束一律带 v6 章节引用。
无法确定/未冻结的机器级字段**显式列入** `missing_machine_fields`（例如：
逐 microstep 转移表、事件 payload schema、non-subflow 计算终态的事件名、
positive delay 是否经 ScheduleTimer、"mandatory recovery closed" 的机器
谓词等）——未臆造任何 Journal Payload、State Shape、ID 派生算法或状态枚举。

**冲突记录（不静默取舍，矩阵 C-4）**：新增 OPCODE rule area 必须修改
`spec/tables/rule-areas.json`，而它是已注册规范源，内容被冻结的 Analysis8
staging 快照（commit `1c25418`，"pin Analysis8 compatibility to exact
registry snapshot"）按 sha256 固定。该修改使 compiler semantics identity
降级为 Unregistered，af-computation `raw_capture` 测试以
`InvalidIdentity` 失败（经临时还原实证为唯一根因；portable-root-export-
revalidation 的 .ace1 golden 亦嵌入旧摘要）。**处置：撤回三项 registry
变更，正式 Rule 注册记为 BLOCKED**，等待用户授权的 staging 重物化。

## C. 实际代码（逐文件）

**新增（12 个文件）**

| 文件 | 内容 | 来源 |
|---|---|---|
| `spec/execution/opcode-normative-sheets-v1.md` | 13 opcode 规范源（1522 行）：共享不变量段（五类决策封闭、latched≠terminal、无外部 I/O、扩展顺序、Live Turn、11 Command、22 事件族、receipt 状态）+ 每 opcode 14 section（锚点 `opcode-<name>`、`opcode-<name>-<section>`） | v6 §22.4/§22.5/§22.8/§22.9/§22.10/§24.2/§24.10/§24.11/§24.12/§24.21/§24.22 |
| `spec/tables/opcode-normative-sheets.json` | 机器投影：13 sheet × 14 section、状态词汇（machine_frozen/frozen_constraints/blocked）、missing_machine_fields、封闭引用集、不变量清单、conformance 声明 | 同上（md 的机器投影） |
| `spec/conformance/opcode/static-cases.json` | 第一层静态 case 注册（12 项，全部 EXACT，逐项绑定校验器检查名） | af-spec opcodes.rs 检查面 |
| `spec/conformance/opcode/scenario-corpus.json` | 第二层语义场景向量 65 条（13 opcode × 5 维度，含 7 项高风险必备用例），事件序列仅用冻结事件名，断言绑定 sheet 不变量 id | v6 §22.4/§24.21 冻结语义 |
| `spec/conformance/opcode/runtime-golden.json` | 第三层 Runtime Golden 清单：13/13 全部 `draft_blocked` + blocker `TODO-ARTIFACT-003`；明示禁止以当前实现生成 expected | v6 §24.22 Oracle 规则 |
| `crates/af-spec/src/opcodes.rs` | 校验器（≈900 行）：12 项检查 + 冻结封闭词汇常量（5 决策/11 命令/22 事件/14 section/状态与维度/risk class）+ serde 模型 | 本阶段 |
| `crates/af-spec/tests/opcode_sheets.rs` | 22 项正反向测试（§E） | 本阶段 |

**修改（5 个文件）**

| 文件 | 变更 |
|---|---|
| `crates/af-spec/src/check.rs` | repo 模式 drift 检查块接入 `opcodes::check_all(&root, abi_rows)`（复用既有 `drift_checks` 标志，零 Layout 变更，corpus 模式不受影响） |
| `crates/af-spec/src/lib.rs` | 注册 `pub mod opcodes` + 文档 + re-export 4 个封闭词汇常量 |
| `crates/af-spec/src/anchors.rs` | 单行 lint 等价改写（`map(..).unwrap_or(false)` → `is_ok_and(..)`），为本地 clippy 1.96.0 全绿所必需；语义完全一致，fwq 1.91.1 gate 下原代码本就干净（如实披露：此文件非 P2 必须改动，属工具链版本兼容一行修复） |
| `spec/conformance/suites.json` | +`SUITE-OPCODE-SHEETS-STATIC`、+`SUITE-OPCODE-SCENARIO-CORPUS`（suite_revision 1→2） |
| `docs/implementation/spec-coverage.md` | §4 重写为 P2 状态（STATIC_VERIFIED/SCENARIO_SPECIFIED/GOLDEN=blocked/RUNTIME=无）+ §4.1 逐 opcode 制品索引 + 冲突 C-4 + §5 TODO-ARTIFACT-004 更新为 PARTIAL(SCENARIO_SPECIFIED) |

**已还原（未保留）**：`spec/tables/rule-areas.json`（OPCODE area）、
`spec/registry/rules.json`（AF-OPCODE-0001..0015）、
`spec/registry/specifications.json`（`agentflow.kernel.opcode-sheets@1`）——
原因见 §B 冲突记录；三文件均回到 HEAD 字节态。

**明确不做**：未改 af-ir 枚举/`case_no`、未新增第 14 个 opcode、未改 ACE1/
HashV1、未新建 digest domain、未实现 Journal/Reducer/Command 执行、未改
任何冻结 corpus 的既有条目、未动 g01 staging 快照与 portable golden。

## D. Conformance 覆盖（三层）

| 层 | 状态 | 证据 |
|---|---|---|
| 第一层 Static Contract Cases | **可执行**：12 项 case 逐项绑定 `opcodes.rs` 的 12 个命名检查，随每次 spec-check repo 运行 + 22 项 cargo test（正/反向）执行 | `spec/conformance/opcode/static-cases.json`；`crates/af-spec/tests/opcode_sheets.rs` |
| 第二层 Semantic Scenario Vectors | **结构可解析可校验**：65 条场景（13 opcode × 5），事件序列 ⊆ 22 个冻结事件名（机器强制），断言 ⊆ 对应 sheet 的不变量 id（机器强制），7 项高风险用例由 `HIGH_RISK_CASES` 常量强制存在；**不声称已验证状态转换结果** | `spec/conformance/opcode/scenario-corpus.json`；validator 检查 9-11 |
| 第三层 Runtime Golden Vectors | **全部 DRAFT/BLOCKED**：13/13 `draft_blocked`（TODO-ARTIFACT-003：无 Reference Interpreter、无冻结状态模型）；校验器拒绝 closed 词汇之外的任何 golden 状态声明；expected 值未以任何当前实现动态生成 | `spec/conformance/opcode/runtime-golden.json`；validator 检查 12 |

独立 expected 的来源：静态层的期望由**冻结 ABI registry 行**（非被测实现）
与封闭词汇常量（逐条引用 v6 章节）构成；反向测试的期望是「校验器必须报错」
这一由测试自身断言的行为。高风险 7 项：PARALLEL FAIL_FAST owned-closure、
RACE loser-effect 保留、RETRY occurrence 分离、TIMEOUT journal-order 决胜、
COMPENSATION_SCOPE UNKNOWN 先 reconcile、CALL_SUBFLOW ACK≠Started、
AWAIT early-signal mailbox。

## E. 测试

**本地预检（cargo 1.96.1）**：`cargo test -p af-spec` → 22/22 opcode 测试 +
既有套件全绿；`cargo test -p af-computation --lib` → 5/5（还原 registry 后
raw_capture 恢复通过）；`cargo clippy -p af-spec --all-targets
--all-features -- -D warnings` → 0 警告；`cargo fmt -p af-spec` → 干净；
`spec-check` → 0 错误。

**fwq 正式 gate（1.91.1；白名单参数）**

| Gate | 命令 | 退出码 | 结果 |
|---|---|---|---|
| fmt | `cargo fmt --all -- --check` | 0 | 通过 |
| spec | `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | 0 | 531 rules（registry 还原态）/ 530 covered / 1 intentionally uncovered（AF-ACE1-0001，既有）/ 0 cross-reference errors；opcode 12 项检查含在内 |
| clippy | `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | 0 | 0 error / 0 warning（`/tmp/p2b-clippy.log`） |
| test | `cargo test --locked --offline --workspace -j 1` | 0 | **88 个测试目标，529 passed / 0 failed / 0 ignored**（最终态 `/tmp/p2c-test.log`；第一次运行退出码 101 = C-4 根因 raw_capture 失败，还原 registry 后全绿） |

**资源门禁是否实际生效**：白名单参数（offline/单 job/双测试线程）实际生效；
cgroup/guardian 采样层因 fwq 缺 venv/cache/build 目录仍未运行（与 P1 相同，
未绕过、未伪称）。

**故障注入证明（校验器能检测错误，而非仅接受正确输入）**——22 项测试中
19 项为负例：删 opcode、加第 14 opcode、改冻结 case_no、改冻结 case 名、
重复身份、缺 section、多 section、未知 Decision、未知 Command、非冻结事件、
决策-事件映射破坏、锚点不可解析、TODO 占位内容、machine_frozen 带缺失字段、
场景引用未知 opcode、场景用非冻结事件、缺高风险用例、golden 谎称 frozen、
静态 case 引用不存在的检查。期望全部为「必须报错」，无一项由被测校验器
动态生成。

## F. 架构不变量

- **Opcode ABI 未动**：`af-ir::ComputationBody` 13 变体与 case_no 零字节
  变更；sheets 投影经 ABI registry 行 drift 检查（sheet_set_matches_abi），
  af-ir 既有测试继续保证 enum↔registry 一致。
- **Journal Authority / Runtime Truth 未动**：无 Journal/Reducer/Command
  实现或状态真相新增；22 事件名与 11 命令名只作为**封闭校验词汇**物化
  （af-spec 常量 + sheets 引用），不新增任何事件或命令。
- **Decision 集未扩大**：`INTERNAL_DECISIONS` 恰为 v6 §24.21 五类；
  `machine_references_closed` 拒绝第六类；决策→事件名映射
  （ComputationRetryDecision↔RetryDecision）由冻结规范确认并被机器强制，
  未改名任何 wire case。
- **已冻结 Canonical 行为未动**：ACE1/HashV1/AFIDL/corpus 既有条目零变更
  （spec-check 全量 digest 校验通过即证明）；g01 staging 快照与 portable
  golden 保持原字节。
- **latched ≠ terminal**：作为 AF-OPCODE-0015 语义（注册 BLOCKED）与
  sheets 共享不变量 + 场景断言覆盖，未引入隐藏 Decision Event。

## G. 风险与阻断

| # | 内容 | 影响 | 建议 |
|---|---|---|---|
| G-1 | **staging pin 阻断正式注册**（C-4）：OPCODE area / AF-OPCODE-0001..0015 / `agentflow.kernel.opcode-sheets@1` 无法进入 live registry，直到 Analysis8 staging 快照被授权重物化（连带 portable-root-export-revalidation golden 再生成） | Rule 层覆盖不变量暂不保护 sheets；sheets 由 drift 接线 + 测试保护 | 用户授权后按 `tools/materialize-native-source-history.py` 流程做独立的重物化阶段 |
| G-2 | Sheets 中 28 处 `missing_machine_fields`（逐 opcode microstep 表、事件 payload schema、非子流计算终态事件名、delay→Timer 关系、recovery-closed 谓词等） | 这些字段不冻结、不可宣称机器规范完成 | 由 Reference Interpreter（TODO-ARTIFACT-003）与 Journal AFIDL 阶段补全 |
| G-3 | TODO-RETRIEVE-001..004（四条会话原文）仍缺 | J/I 轮 Agent 规则、PA–RU 条款无法逐条核对 | 取得原文后按 SPEC §10 元数据补录 |
| G-4 | gate 适配层（cgroup/guardian）在 fwq 仍缺失 | 正式 gate 无资源采样护栏 | 环境重建需审批（与 P1 相同） |
| G-5 | 本地 clippy 1.96.0 与 fwq 1.91.1 的 lint 代差（本轮已将 anchors.rs 一行等价改写以双工具链全绿；af-flow/af-contract 的既有 5 条警告仍在，未触碰） | 跨工具链 CI 需注意 | 未来工具链升级时单独机械修复 |
| G-6 | 场景向量的断言仅绑定不变量 id + 自然语言 statement；语义断言 DSL 未定义 | 第二层是结构校验，非语义执行 | P4/P5 引入 Reference Interpreter 时定义断言求值 |

## H. P3 输入（Compiler/Plan 阶段可复用）

**可直接依赖（已验证）**

- `af_spec::opcodes`：`check_all(root, abi_rows)`、封闭词汇常量
  （`INTERNAL_DECISIONS`、`DECISION_EVENT_MAP`、`RUNTIME_COMMANDS`、
  `JOURNAL_EVENT_FAMILY`、`SHEET_SECTIONS`、`FROZEN_OPCODES`）、serde 模型
  （`SheetsFile` 等）——Plan/Compiler 工具可复用同一封闭词汇做静态校验。
- `spec/tables/opcode-normative-sheets.json`：机器可读的逐 opcode 约束、
  不变量 id 与 missing 字段清单——Compiler 报错信息与文档投影可直接引用
  不变量 id。
- `spec/conformance/opcode/`：三层 corpus 结构（static/scenario/golden）
  与 suites 表条目——P3 的 Plan 层 conformance 可沿用同一 case schema。
- `af-spec` 既有能力：`SpecCheck::repo`、`Layout`、anchors、fs canonical
  JSON、ABI 校验——本轮全部复用，未新建竞争性校验体系。

**待解决问题（进入 P3 前需决策）**

1. G-1 staging 重物化是否授权（决定 AF-OPCODE 规则能否正式注册，以及
   后续所有 registry 增长的流程）。
2. P3 范围：建议 Compiler/Plan 层以 `agentflow.kernel.opcode-sheets@1`
   的 machine_frozen 段（静态输入形状）为锚，先做 Plan → opcode 静态
   一致性检查（复用本轮检查 API），执行语义仍等 TODO-ARTIFACT-003。
3. 事件 payload schema（Journal AFIDL）与 State Shape 仍未冻结——G-2
   清单是 P4/P5 的输入，不应由 P3 臆造。

**边界确认**：本轮止于 P2；未执行 P3/P4/P5 任何条目。
