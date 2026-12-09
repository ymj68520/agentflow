# P1 开发报告 — SPEC 驱动的架构基线核验与 Canonical 基础实现

> **阶段**：P1（任务书：以 `docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md`
> 为入口，完成仓库现状审计、SPEC 可追踪映射、Canonical Encoding / Hash /
> Identity 基础核验与补充实现）。
> **日期**：2026-10-25。
> **边界**：本报告只覆盖 P1。未进入 P2；未提交、未 push、未合并。

## A. 执行环境

| 项目 | 值 |
|---|---|
| 本地工作区 | `/home/ymj68520/projects/agentflow`（审计与文档编写） |
| 主开发工作区 | `ssh fwq` → `~/projects/agent-r5g2-linux-validation/workspace`（host key 已在 `known_hosts` 中为固定 ed25519 记录；代码执行与全部正式 gate 在此进行） |
| 分支 | `linux/linux-primary-migration`（两台机器一致） |
| 起/止 HEAD | `af141ea`（`docs(spec): add consolidated architecture specification (2026-10-25)`）→ 未产生新 commit，止于同一 HEAD 的未提交工作区改动 |
| 起始工作区状态 | 干净（两台机器 `git status --porcelain` 均为空） |
| 结束工作区状态 | 未提交增量，见 §C；两台机器文件内容一致 |
| 工具链 | fwq：cargo/rustc 1.91.1（历史 gate 证据所用工具链，5.9G 热构建缓存）；本地：cargo/rustc 1.96.1（仅用于预检迭代，见 §D/F） |

**已识别的构建约束**（`AGENTS.md` + `engineering/policies/thesis-fast-dev-v1.json`）：

- 正式 gate 命令白名单：`fmt --all -- --check`、
  `clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings`、
  `test --locked --offline --workspace -j 1`、
  `run --locked --offline -j 1 -p af-spec --bin spec-check -- check`；
  资源数值限制 jobs 1 / RUST_TEST_THREADS=2 / offline 全部遵守。
- **偏差（如实记录）**：`tools/run-thesis-gate.py` 所依赖的
  `../venvs/linux-primary-v1/bin/python`、`../cache/cargo-linux-primary-v1`、
  `../build/linux-primary-v1` 在 fwq 与本地均已不存在，cgroup/guardian
  适配层无法运行。本轮以白名单同参数直接执行 cargo（无 cgroup 采样护栏，
  数值限制已遵守）。恢复该基础设施属于环境重建事项，见 §F-1。
- 本地镜像曾缺锁定依赖缓存；`cargo fetch --locked`（按 Cargo.lock 精确
  版本 + 校验和，经 ustc 镜像）恢复后可离线编译，仅用于预检。
- fwq 资源：32 核 / 31 GiB 内存 / 磁盘空闲 48 GiB（≥ 政策下限 20 GiB）。
  无 sudo；未改全局 PATH/toolchain/cache；未触碰十个冻结 worktree。

## B. SPEC 覆盖

完整矩阵见 `docs/implementation/spec-coverage.md`。摘要：

**既有实现（本轮核验复用，未重写）**

- ACE1 全部 14 条注册表规则（AF-ACE1-0001..0014）：schema-directed
  deterministic UTF-8 JSON subset、NFC、unsigned UTF-8 byte key 排序、
  重复 key / NFC 等价重复 key 拒绝、missing≠null≠unit≠Option 五态、
  机器数值字符串化、float64 16 位小写 hex、base64url、closed enum/variant
  fail-closed —— `crates/af-core`（encode/decode/shape/value/decimal/
  base64url/primitive），corpus `spec/conformance/encoding/*.json`
  （corpus_revision=2）。
- HashV1 公式与全部 7 条规则（AF-DIGEST-0001..0007）：
  `SHA256("AF\0" || domain || "\0" || payload)`、封闭 14-domain registry
  （`spec/tables/hash-domains.json` 与枚举 drift 测试）、DigestRef 终身
  携带 domain、64 位小写 hex —— `crates/af-core/src/digest.rs`，corpus
  `spec/conformance/digest/*.json`。
- AFIDL1 grammar（17 个 `.afidl` 模块）、spec-registry（531 条 `AF-*`
  规则、775 active、spec-check 覆盖不变量）—— phase-02 系列成果。
- Semantic IR / 13 Opcode 封闭集 / 契约行 crate —— phase-03/04 系列成果
  （runtime 执行语义不在内，`af-core` crate 文档明确声明）。

**本轮新增（P1 增量）**

- `af-core::identity`：v6 §22.3 五类身份分类的封闭类型边界
  （Stable Logical / Immutable Revision / Content Digest / Runtime
  Occurrence / Authority-Lease），marker sealed、uninhabited；
  `DigestRef`、`DigestRefValue` 归类 ContentDigest，
  `ComponentIdentity`、`SpecificationId` 归类 StableLogical；跨类别替代
  为编译错误（compile_fail doctest 机器验证）。
- `docs/implementation/spec-coverage.md`：SPEC→代码追踪矩阵（规则分级
  CONFIRMED-BASELINE/CONFIRMED-ROUND/DERIVED/TODO-*；状态
  IMPLEMENTED/PARTIAL/NOT_IMPLEMENTED/BLOCKED/UNVERIFIED；冲突
  显式记录于矩阵 §3，包括 digest 公式示意差异 C-1、TODO-ARTIFACT-002
  与实物滞后 C-2、Session 编号非规则 C-3）。

**未实现 / 无法确认（均如实标注，未自行假定）**

- Runtime Occurrence / Authority-Lease / Immutable Revision 三类身份的
  具体类型：属后续 runtime / publishing 阶段；AgentInstance/Session 基数
  等原文缺（TODO-RETRIEVE-003）。
- Journal/Reducer/Runtime Command/Started Barrier/Executor 等运行时语义：
  NOT_IMPLEMENTED（TODO-ARTIFACT-003/004/005）。
- 四条会话原文（H1–…–RU1–RU20 的逐条条款）：TODO-RETRIEVE-001..004，
  BLOCKED。

## C. 实际代码变更（逐文件）

| 文件 | 变更 | 原因 / 对应规范 | 测试 |
|---|---|---|---|
| `crates/af-core/src/identity.rs` | **新增**（210 行）：五类身份封闭分类。`CategoryMarker`（sealed）+ 5 个 uninhabited marker enum + `CATEGORY_NAMES` + `IdentityCategory` trait + `require_category`/`category_name` 助手；`DigestRef` 归类 ContentDigest；模块文档含 compile_fail 与正向 doctest | SPEC §4.1 / v6 §22.3（CONFIRMED-BASELINE） | 单元测试 2 例；doctest 2 例（其一 compile_fail）；`tests/identity_categories.rs` 4 例 |
| `crates/af-core/src/lib.rs` | 注册 `pub mod identity` + re-export 7 个符号；crate 文档加第 5 项说明 | 同上 | 同上（经 af-core 全部测试目标回归） |
| `crates/af-core/tests/identity_categories.rs` | **新增**：五类名称集合精确断言、DigestRef 类别断言、类别名 ∉ HashV1 domain registry、display 形式不构成跨类别身份坐标 | SPEC §5 测试项 1/5/6/7 | 4 例 |
| `crates/af-idl/src/specification.rs` | `impl IdentityCategory for SpecificationId`（StableLogical）+ 测试：logical 坐标 ≠ digest domain、display 不解析为 digest | SPEC §4.1「优先既有 nominal ID 机制」 | 1 例 |
| `crates/af-contract/src/model.rs` | `impl IdentityCategory for ComponentIdentity`（StableLogical）+ 测试：身份字段非 digest domain | 同上；B0B-D1 身份/digest 分离 | 1 例 |
| `crates/af-semantic/src/types.rs` | `impl IdentityCategory for DigestRefValue`（ContentDigest）+ 测试：digest 与 logical 坐标为不同字段 | 同上 | 1 例 |
| `docs/implementation/spec-coverage.md` | **新增**：追踪矩阵（§1 Canonical 基础 19 行、§2 五类身份逐类核对、§3 冲突/重复/兼容、§4 runtime 基线、§5 TODO 镜像、§6 维护规则） | 任务 §三 | — |
| 本报告 | **新增** | 任务 §七 | — |

**明确不做**：未改 ACE1 字节、未改 corpus（`spec/conformance/**`）、未改
registry（`spec/registry/**`、`spec/tables/**`）、未新增 digest domain、
未改任何既有函数签名、未触碰 runtime/journal/opcode 语义、未引入第二套
Canonical/Identity 系统。

## D. 测试证据

**fwq 正式 gate（官方工具链 1.91.1；env：`CARGO_NET_OFFLINE=true`
`CARGO_BUILD_JOBS=1` `RUST_TEST_THREADS=2`）**

| Gate | 命令（白名单形式） | 退出码 | 结果 |
|---|---|---|---|
| fmt | `cargo fmt --all -- --check` | 0 | 通过 |
| spec | `cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- check` | 0 | 775 active rules / 17 AFIDL modules / 0 cross-reference errors |
| clippy | `cargo clippy --locked --offline -j 1 --all-targets --all-features -- -D warnings` | 0 | 0 error / 0 warning（`/tmp/p1-clippy.log`） |
| test | `cargo test --locked --offline --workspace -j 1` | 0 | **87 个测试目标，507 passed / 0 failed / 0 ignored**（`/tmp/p1-test.log`；含 16 个 Doc-tests 目标） |

新增测试均在 fwq 全量运行中确认执行：`identity::tests::*`（2）、
`identity_categories`（4）、`is_a_stable_logical_identity_never_a_digest_coordinate`（1）、
`component_identity_is_a_stable_logical_identity`（1）、
`digest_ref_value_is_a_content_digest_not_a_logical_identity`（1）、
compile_fail doctest（1，确认跨类别混用**无法编译**）。

**本地预检（cargo 1.96.1，仅迭代用）**：`cargo check --locked --offline
-p af-core -p af-idl -p af-semantic -p af-contract` → 0；
`cargo test` 同四 crate → 全部通过；clippy 三 crate `-D warnings` → 0；
`cargo clippy -p af-contract`（不带 `-D`）暴露 5 条**既有**警告
（af-flow 1 + af-contract 4，均为 clippy 1.96.0 新 lint
`unnecessary_sort_by`，位于本轮未触碰的 `canonical.rs`/`universe.rs`，
fwq 1.91.1 官方 gate 下不存在）→ 判定为修改前已存在、工具链版本差异，
未越界修复（见 §F-3）。

**测试期望独立性**：全部 golden/negative corpus 来自独立 Python 实现
（`tools/gen-conformance.py`）一次性冻结；新增身份测试的期望值（五类名称、
registry 拒绝行为）直接来自规范文本，非实现自证。

## E. 架构一致性检查

- **未引入新 Authority**：identity 模块只做分类，不分配 ID、不建许可/租约
  对象；按附录 A §25.6 检查，无新 Truth Plane。
- **未引入新持久化真相 / Runtime 状态路径**：无 Journal/Reducer/Command/
  Checkpoint 变更或新建；无任何 IO。
- **未引入新 ID 或兼容性变化**：无 wire 格式、digest domain、registry、
  corpus 变更；13 Opcode 集与语义未动；未实现 vNext 能力（multiwriter/
  CRDT/detached child/dynamic plan mutation）。
- **既有 Canonical/Identity 调用方回归**：全 workspace 507 测试 0 失败、
  spec-check 0 错误、clippy 0 警告 —— 无非预期回归。
- 类别声明符合 orphan rule 且落位于类型所在 crate，未在 af-core 外产生
  对 af-core 私有结构的反向依赖。

## F. 风险与阻断

| # | 内容 | 影响 | 建议 |
|---|---|---|---|
| F-1 | gate 适配层（`tools/run-thesis-gate.py` + cgroup/guardian）所需 `../venvs/linux-primary-v1`、`../cache/cargo-linux-primary-v1`、`../build/linux-primary-v1` 在 fwq 缺失 | 正式 gate 无资源采样护栏；本轮以白名单同参数直接执行 | 需要环境重建决策（属资源/基础设施审批，非本轮可自行恢复） |
| F-2 | TODO-RETRIEVE-001..004：四条会话原文缺失 | PA–RU 各轮、J/I Agent 规则无法逐条落地；矩阵相应行 BLOCKED | 取得会话导出后按 SPEC §10 元数据补录 |
| F-3 | clippy 1.96.0 新增 lint `unnecessary_sort_by` 在既有 `af-flow/src/canonical.rs:122`、`af-contract/src/{canonical.rs:151,187}`、`universe.rs:243,442` 触发 5 条警告 | 仅影响升级到 ≥1.96 工具链的 CI（官方 fwq 1.91.1 干净）；均为排序等价改写，非语义问题 | 未来若升级工具链，单独小 PR 机械修复，勿与语义变更混合 |
| F-4 | Occurrence/Authority-Lease/Revision 身份类型未实现 | 五类身份中三类仅「类别保留」 | runtime / publishing 阶段落地类型后补类别声明（机制已就绪） |
| F-5 | TODO-ARTIFACT-002 的「独立实现一致」为 corpus 生成时的一次性双实现（Python 生成器冻结 + Rust 消费），无常驻双实现 CI | 跨实现持续一致性无自动保障 | 后续阶段可考虑把 Python 校验器纳入常规 gate（需资源审批） |
| F-6 | 本地镜像 cargo 1.96.1 ≠ fwq 1.91.1 | 本地预检结论可能与官方 gate 有 lint 差异（已实际发生，见 F-3） | 以 fwq gate 为准；本地仅作快速迭代 |
| F-7 | 整合版 SPEC §8 的 TODO-ARTIFACT-002 表述与仓库实物存在滞后（corpus_revision=2 已存在） | 文档与实物不一致风险 | 已记录矩阵 C-2；待会话原文校订时修正 SPEC 文本 |

## G. P2 输入

**可直接依赖（已验证）**

- `af_core::identity::{IdentityCategory, CategoryMarker, require_category,
  category_name, StableLogical, ImmutableRevision, ContentDigest,
  RuntimeOccurrence, AuthorityLease}`：后续为 Runtime Occurrence 类型
  （Run/Epoch/ScopeInstance/Invocation/Attempt）与 Authority/Lease 类型做
  类别声明时，无需再改机制。
- `af_core::{DigestRef, DigestDomain, hash_v1}`：Journal event payload /
  Runtime Command payload / SemanticExecutionState digest 的唯一实现路径
  （domain 已预注册）。
- ACE1 encode/decode + 冻结 corpus：后续 Plan/Manifest/Journal 对象
  canonical 化直接复用；fail-closed 语义已被 corpus 锁定。
- `spec-check`（af-spec）：新增规范模块/规则时的机器校验入口。

**待解决问题（进入 P2 前需决策）**

1. P2 范围选择：建议优先级为 ① Journal Event Envelope / EventKey
   dedupe 语义的 AFIDL 化（依赖 F-2 的 K 轮原文），或 ② 13 Opcode
   normative sheet → conformance vectors（TODO-ARTIFACT-004，规范已在
   v6 §22.4 有全文）。② 可独立于会话原文启动。
2. F-1 环境重建：是否恢复 venv/cache/build + cgroup gate（影响后续所有
   阶段的证据形态）。
3. DigestDomain registry 是否需要为 P2 对象新增 domain（新增走正式
   registry 决策流程，禁止实现自行拼接）。
4. TODO-RETRIEVE 会话导出的获取方式与时点。

**边界确认**：本轮止于 P1；未执行 P2 任何条目。
