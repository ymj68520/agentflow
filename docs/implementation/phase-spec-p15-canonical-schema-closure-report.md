# P15 — Canonical Schema Decision Closure / Plan–Journal Contract Refinement / Approval Readiness

> **文档编号**：AF-PHASE-P15-REPORT@1
> **日期**：2026-11-05
> **范围**：执行三项已授权设计方向（ND-01/C-B、ND-03/C-B、ND-11/C-A），完成 ND-02 重复边
> 政策实证、版本作用域收敛分析、ND-06 受限前置审查与审批包拆分。
> **定位**：DESIGN_DIRECTION_AUTHORIZED 不等于 RATIFIED；无编号分配、无 Golden Freeze、
> 无 Staging Rematerialization，全部发布门保持阻断。

## A. 环境与 Git

| 项 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| Branch / HEAD（零提交） | `linux/linux-primary-migration` / `af141eaa3b…cc327` | 同 |
| P15 起点（两机实测一致） | 213 porcelain（197 untracked + 16 tracked），聚合 `39e66df3…`，1124 passed/0/0，149 result 行 | 同 |
| 资源条件 | offline、locked、`-j 1`、`RUST_TEST_THREADS=2` | 同 |

P15 新增/修改（无 Cargo.toml/lock 变更，无新 crate，无新依赖）：

| 文件 | 性质 |
|---|---|
| `af-spec/src/runtime_schema_closure.rs`（2196 行） | 新增：SCV-001..017、方向授权表、PlanCore 五字段合同、重复边三策略模拟器、envelope 双类型矩阵、ND-06 前置、独立 Oracle Runner、投影 |
| `af-spec/src/runtime_version_scope.rs`（456 行） | 新增：三层版本作用域、五值解析候选、七条 replay 规则、recovery 分类、投影 |
| `af-spec/src/runtime_approval_evidence.rs`（258 行） | 新增：P14 六包的 9 item P15 拆分投影 |
| `tools/schema-closure-oracle.py`（564 行，stdlib only） | 新增：独立 Python 生成器，53 case，实验 A-E |
| `af-spec/src/lib.rs`、`src/bin/spec-check.rs` | 修改：注册三模块；新增 `schema-closure [export plan\|duplicate-edge\|envelope\|version\|packets\|counterexamples]` |
| `af-spec/tests/schema_closure.rs`（813 行） | 新增：54 测试，覆盖任务 §15 全部 46 项清单与全部 SCV 码 |
| `drafts/runtime-schema-closure/*` | 新增：5 份字节钉死投影 + 1 份 Python 语料 + README |
| 4 份主题文档 + coverage §19 + 本报告 | 新增 |

终态聚合 hash 见交付消息（不入报告正文，自引用纪律）。

## B. 授权边界

- 机器表 `AUTHORIZED_DIRECTIONS` 记录 4 行：ND-01/C-B、ND-03/C-B、ND-11/C-A 为
  DESIGN_DIRECTION_AUTHORIZED（各带 allowed/denied scope 清单），ND-02/C-B 为 ON_HOLD。
- 隔离守卫：未授权候选的选择声称 → SCV-001；任何 ratified 声称 → SCV-002；
  正式 Decision Register、P10 成熟度、field_no、golden 均无写入路径。
- ND-11 的作用域选择明确在 denied 清单中；三作用域禁止合并（投影 `scopes_merged=false`）。

## C. PlanCore Candidate（ND-01/C-B）

- 五字段 candidate record，每字段 14 项合同属性（field_path…compatibility_impact）；
  原语字段（semantics_version、record_version u32）实验可编码，三个复合列表/digest-ref
  字段保持 NOT_EXECUTABLE_MISSING_SCHEMA 并列出具体编号缺口。
- 九类排除对象由 `verify_plan_exclusions` 可执行拒绝（SCV-007），合法五字段不误拒；
  缺 Pin fail-closed 与空列表合法性写入 null_missing_policy。
- 变异：独立 Python base/mutant 字节相异（实验 A）；错误 domain 字符串不可解析；
  P3 digest 计算路径零修改，PlanCoreDigest golden 零接触。

## D. LockGraph Duplicate Policy（ND-02，最高优先级）

- 三策略模拟器对 7 fixture + 冲突输入输出独立 expected（实验 B，24 case）：
  G2 上 REJECT=`REJECTED_DUPLICATE_EDGE`、NORMALIZE 依赖数 2、PRESERVE 依赖数 3；
  G5 重排同集合 identity 不变；G6 自依赖/G7 环三策略均 `REJECTED_CYCLE`；
  冲突记录三策略均 `REJECTED_CONFLICTING_RECORDS`；G1 空图有定义。
- **分歧实证**：G2 上 NORMALIZE/PRESERVE 的 LockGraph identity_hex 不同，而 PlanCore
  闭包 identity 政策不变——LockGraph preserve 重复 vs PlanCore normalize 的不一致被显式
  记录（SCV-004 守卫），未被静默修复。
- 模拟器 identity 为分帧普通 SHA-256，显式非 HashV1 domain digest；P3 两文件零修改。
- 推荐 NORMALIZE（与 PlanCore 现状一致、消除身份分歧），依据与批准后代码范围写入
  `runtime-lockgraph-duplicate-policy-review.md`；推荐不自动生效，edge identity 八类
  前置阻断保留。

## E. Journal Candidate/Committed（ND-03/C-B）

- 15 字段双类型矩阵与 P11 `ENVELOPE_FIELD_DRAFTS` 逐名对齐；放置标签
  （CANDIDATE_ONLY/COMMITTED_ONLY/SHARED/DERIVED/OPERATIONAL/REPLAY）与四列权威归属机器化。
- Candidate 禁止字段扩为 6 项（P11 四字段 + writer fence + payload_digest）；
  10 个双向负例 ENV-NEG-01..10 带稳定码（SCV-007/015/016/017），独立 Python 语料双向执行。
- Run/Epoch 绑定校验（错误 epoch → SCV-017）；P5 struct 未提升为 AFIDL（投影
  `p5_struct_promoted_to_afidl=false`）；结构排除不等同真实 Ingress 验证，文档显式说明边界。

## F. Version Scope（ND-11/C-A）

- 三作用域对比表（独立升级性、replay 影响、upcaster、拒绝层）；五值解析候选在独立
  Python 参考与 Rust 间 6 向量全对齐，含 CONFLICT（已知 envelope 但不在 family 兼容集）、
  UPCAST_REQUIRED（显式注册 upcaster 才可达）与 MISSING_SCHEMA。
- Replay 七规则全部可执行；checkpoint 回退与 journal 硬失败的恢复差异由
  `classify_recovery` 区分；draft token（0-draft/1-draft）→ SCV-010，正式版本自 @1 起。
- 无 mutable latest 查找路径；未知版本默认接受 → SCV-009。

## G. ND-06 前置审查

六字段 EventKey 候选（含独立 delivery_id）；takeover 不变性可执行；
`nd06_formal_completion_allowed()` 恒 false，ND-03 硬依赖在 P15 不满足；ND-10 domain
不做决定，14 domain 表不变。

## H. Independent Oracle

- `tools/schema-closure-oracle.py` 仅用 stdlib，独立实现 ACE1 原语、分帧材料化、三策略、
  版本解析、dedupe/takeover 规则；53 case（A=3、B=24、C=10、D=12、E=4），
  全部 freeze_eligibility=BLOCKED，Rust 53/53 verdict 通过。
- 篡改负例：expected 字节篡改失败、provenance 改 Rust 生成器 → SCV-011、marker 删除 → SCV-011；
  GOLDEN_FROZEN 标记在加载期被拒。P12/P13/P14 既有 oracle 全部继续通过，层级不混计。

## I. Compatibility

- 消费者事实不变：无已发布 wire consumer、P5 无 durable backend、仅内部模型/夹具；
  无当下生产迁移负担，未来兼容边仅在正式化时产生。
- P3 内部行为差异（重复边）被量化但不修改；ND-09/ND-06 的版本化迁移义务与
  DIGEST_MIGRATION_INVENTORY 保持一致；冻结 corpus/registry/domain 零修改。

## J. Approval Packets

P14 六包拆为 9 个 P15 item（见 `runtime-approval-packets-p15.md` 与机器投影）：
AP-01 拆为 ND-01（授权）/ND-02（ON_HOLD）；AP-02 拆为 ND-03（授权）/ND-11（原语授权、
作用域开放）；AP-03..06 阻断原样保留。P14 投影文件字节零漂移（decision-review 门禁证明）。

## K. Readiness（实测）

- `ratified`：0（决策与 packet 两个层面）；
- `MACHINE_REGISTERED`：0；`FIELD_CLOSED`：0；`CONFORMANCE_FROZEN`：0；
- P10 聚合 **RELEASE_BLOCKED**；P3 publish gate 三 blocker 原样；
- `spec-check schema-closure`：SCV 错误 0、oracle 53/53、五投影字节同步。

## L. Test Gate（两机）

| 命令 | 本地 1.96.1 | fwq 1.91.1 |
|---|---|---|
| `cargo fmt --all -- --check` | FMT_OK | EXIT 0（FMT_OK，`/tmp/p15-fwq-validation.log`） |
| 原六个 spec-check 子命令 | 全 EXIT 0（P10–P14 结论不变，P14 投影零漂移） | 全 EXIT 0（`/tmp/p15-fwq-{check,runtime-contracts,runtime-drafts,field-closure,canonical-material,decision-review}.log`） |
| `spec-check schema-closure` | EXIT 0：0 SCV / 53 oracle / RELEASE_BLOCKED | EXIT 0，输出一致（`/tmp/p15-fwq-schema-closure.log`） |
| Python `tools/schema-closure-oracle.py` | 53 case；跨机独立重生成 corpus md5 一致 | 独立重生成 md5 相同 |
| workspace clippy `-D warnings` | EXIT 0 | EXIT 0（CLIPPY_OK，`/tmp/p15-fwq-clippy.log`） |
| workspace test | **1178 passed / 0 failed / 0 ignored，150 result 行，EXIT=0**（`/tmp/p15-full-test-local.log`） | **1178 passed / 0 failed / 0 ignored，150 result 行，EXIT=0**（`/tmp/p15-fwq-full-test.log`，TEST_OK） |

af-spec 测试数：5+10+3+22+4+40+43+38+33+48+**54** = 300（较 P14 的 246 净增 54）。
三层状态：① Cargo 白名单验证；② guardian/cgroup 未运行（适配层缺失，未授权恢复）；
③ 受监管正式 Gate 不可标记，维持 BLOCKED。

## M. 架构不变量

无第二套 Compiler Semantic Identity（模拟器显式非 HashV1）；无第二套 Journal Truth；
candidate 不拥有 canonical writer authority；无新增 Event/Command/Decision/Opcode（22/11/5/13 不变）；
无新增 digest domain（14）；正式 ABI（775）/SpecificationId（74）/规则（531）未改；
P3 publish gate 未改；P10 readiness 未打开；Runtime Golden 未冻结；Staging/Portable golden 未修改；
无第二套 encoder（ACE1 实验复用 P13 `encode_experimental`）；HEAD 不变，零 Commit/Push/Merge。

## N. 风险与阻断

ND-02 政策未裁定（ON_HOLD）；ND-11 版本作用域未裁定；ND-04 payload schema 缺失；
ND-05 EventId 缺源；ND-07/08 时间语义缺源；ND-10 dedupe domain 未裁定；C-4；NAMING-1；
P3 三 blocker；Production Durable Backend；Production Reducer；TODO-RETRIEVE-001..004；
TODO-ARTIFACT-006；guardian/cgroup。

## O. 下一阶段输入（用户可直接选择的最小决策）

1. **ND-02 三策略选择** — APPROVAL_REQUIRED：REJECT / NORMALIZE（推荐，附分歧证据）/ PRESERVE；
2. **ND-11 版本作用域选择** — APPROVAL_REQUIRED：Envelope / PayloadType / Family 的边界与兼容矩阵；
3. **ND-01 字段结构正式裁定条件** — READY_FOR_APPROVAL：五字段合同 + 实验证据已齐，待 AFIDL_NUMBERING 授权；
4. **ND-03 权威矩阵正式裁定条件** — READY_FOR_APPROVAL：双类型矩阵 + 10 负例已齐，待编号授权；
5. **ND-06 是否进入下轮规范裁定** — BLOCKED_MISSING_SOURCE（前置 ND-03 闭包）；
6. **仍须补 Normative Source 的事项** — BLOCKED_MISSING_SOURCE：ND-04/05/07/08；
7. 全部 draft 字节与 UNDECIDED 单元 — STILL_EXPERIMENTAL；批准后实施动作 — READY_FOR_IMPLEMENTATION_AFTER_APPROVAL。

**P15 在此停止。未授权不执行 Commit/Push/Merge、RATIFIED 写入、正式 AFIDL/ABI 注册、
Registry 修改、Analysis8 重物化、portable golden 更新、Runtime Golden 冻结、外部系统连接或进入 P16。**
