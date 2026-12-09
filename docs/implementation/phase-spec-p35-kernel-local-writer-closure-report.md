# Phase Spec P35 — Kernel-backed Local Writer Exclusion / Commit Linearization Closure

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN / freeze_eligibility=BLOCKED / ratified=false
> 阶段裁定目标：`P35_LOCAL_KERNEL_WRITER_CLOSURE_VERIFIED`（advisory 上限，不扩张为生产/断电/敌对防护）。
> 所有数字来自本机实测；证据文件位于 `docs/implementation/evidence/p35-logs/` 与
> `docs/implementation/drafts/runtime-kernel-local-writer-closure/`。

## A. Environment / Git

| 项 | 值 |
|---|---|
| host | Linux x86_64（本地受控工作站，非 fwq 远程） |
| git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327` |
| branch | `linux/linux-primary-migration` |
| 构建纪律 | `--locked --offline -j 1`；测试 `RUST_TEST_THREADS=2`；零网络、零 commit/push |
| 工具链 | rustc/cargo 1.96.1（钉版）；另有 1.92.0；精确 1.89 未安装 |
| Cargo.lock MD5 | `bb48df4897a17ca3d2281e303f6250f0`（与 P34 末态相同，零新依赖） |
| 工作区清单 | `tools/workspace-manifest-md5.py`：total_paths=1011，tracked_modified=17，untracked=994（自引用一次性漂移，按既有合同披露） |

## B. Authorization / Scope

授权范围限定：af-audit-runtime 的受保护文件提交路径、af-spec Gate 27、release probe 工具与
P35 证据/投影目录。未授权任何生产 durable backend、外部 provider、分布式协议或真实断电实验。
新代码零 `unsafe`、零网络、零环境变量扩张（除既有的显式实验门 `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
与 `AF_P35_LOCK_CHILD_EXE`/`AF_P35_TAKEOVER_EVIDENCE` 风格覆盖变量）。

## C. Baseline

P34 末态基线保持：P33 门 160 例、P34 门 168 例（96 RUNTIME/27 受控终止）、26 门禁、
release probe 132、LCR/DLV/AUV 诊断零重编号、14 digest 域 / 22 journal events /
11 commands / 13 opcodes / 5 internal decisions / ABI 775 / Spec 74 / Rules 531。

## D. GAP-P35-01..03 关闭证据

| Gap | 内容 | 关闭实现 | 测试 |
|---|---|---|---|
| GAP-P35-01 | record lock 无内核排他性 | `LocalKernelWriterGuard` = open path + `File::try_lock()` flock(LOCK_EX\|LOCK_NB) + 身份校验 + 双重提交验证 | KL-01..16、PC-01..24 |
| GAP-P35-02 | 验证窗口内 lock 可被替换 | 提交入口与 pointer 发布前两次 `(dev,inode)` 校验；unlink+重建即失败关闭 | gap01..03、SC-04/09、CL-02 |
| GAP-P35-03 | lock 内容替换对守卫不可见 | 守卫只信任 held descriptor 身份，不回读路径内容；内容篡改不影响锁判断 | gap03、TK 系列 |

## E. Kernel Lock Identity

`VerifiedLocalLockIdentity { device, inode }` 字段私有，仅能由 held metadata 构造；
`LocalWriterLockEvidence` 暴露只读观察。别名路径（symlink/`.` 段）规范化到同一 inode（SC-03）；
替换后 held fd 与路径 inode 分叉 → KLV-009/011（SC-04/09）。Release probe 133/134 封死外部构造。

## F. Commit-time Lock Enforcement

- 旧 `LocalFileTransactionStorePrototype::commit` 改为无条件 `Err(DLV::SandboxSingleWriterViolation)`（DLV-006），零文件副作用（CL-01、SC-10）。
- 唯一成功入口 `commit_with_kernel_guard`：入口 `validate_commit`（身份/纪元/修订）+ 发布前 `revalidate_identity`。
- `BarrierControlledTransactionStore::commit_barriered` 强制双 guard；子进程 `p34-crash-child` 在 record guard 之后持内核 guard。
- 内存型 commit（repair/da/protected/ storage contract）零 fs I/O，明确不在文件锁作用域（清点登记，不扩张范围）。

## G. Writer Epoch / Pointer Fence

epoch 落后 fence → KLV-017（CL-04、SC-05、TK-11）；foreign store → KLV-018（SC-02、R-04）；
pointer/expected 修订漂移 → KLV-019/020（CL-03、KL-10/13、SC-06、TK-08）。
两个独立 open description 下同时成功数实测恒为 0（R-08、PC-01..12、KL-16）。

## H. Probe Integrity

`verify-independent.py` 逐探针独立 scratch crate 编译（共享 CARGO_TARGET_DIR），
144/144 INDEPENDENTLY_VERIFIED、0 环境错误、诊断全部落在探针自身 span；
自校验三类（allowed 构建、denied 拒绝、中和检测）全 FAIL-CLOSED。P35 新增 133..144
覆盖 guard/identity/record/store/run-identity 私有构造、私有 commit 核心、snapshot 私有模块、
guard 字段写、私有 opener/encoder/sync helper、私有 pointer 常量。

## I. MSRV Contract

af-audit-runtime 声明 `rust-version = "1.89"`（file_lock 稳定版），工作区地板保持 1.85；
src 树 `incompatible_msrv` 出现次数=0（Gate S-07 机器校验）；13 处 let-chain 等为真实 lint 修复，
无 scoped allow 替代。精确 1.89 工具链未安装 → 裁定为 DECLARED_AND_TESTED_ABOVE_MINIMUM（1.92.0/1.96.1 实测），
禁止虚标精确版本验证（tamper-12 自校验）。

## J. Sandbox Cleanup

CU-01..08 全绿：正常清理幂等、foreign owner（DLV-004/LCR-039）、未知文件保留（KLV-043）、
持锁/活子进程拒绝（LCR-040）、symlink 逃逸（DLV-003，外部 sentinel 字节不变）、
UNKNOWN 恢复证据保留（LCR-042）、run 间隔离。全部沙箱位于
`target/p35-local-writer|p35-gate-sandbox|p35-probe-sandbox`；`/tmp` 只读清点
（123 个 P11–P34 历史目录 + 17 个操作员临时件，零名称匹配删除，零 P35 测试泄漏）。

## K. Takeover / ACK

TK-01..12 逐案 18 字段 JSON（`evidence/p35-logs/takeover/`）：6 in-process、2 real-process、
1 fault-injection、3 真实受控 SIGKILL（generic 模式诚实写 NOT_RUN 记录）。五条禁止推断均有执法：
flock 释放不推 NOT_APPLIED（TK-05 HISTORY_UNKNOWN/孤儿 LCR-019）；ACK 丢失仅查询
（TK-07 PUBLISHED_ACK_UNKNOWN + LCR MissingAckInferredNotApplied）；pointer 存在不等于断电证据
（LCR-044/KLV-047）；恢复不产 witness；provider_unknown_blocked 恒为 ProductionEvidenceBlocked。
P34 的 27 项汇总终止证据不回填逐案明细。

## L. Probe Semantic Coverage

`semantic-coverage.py` 产出 144 行九字段映射：135 PRIVATE_BOUNDARY_COMPILE_VERIFIED、
8 PUBLIC_API_RUNTIME_GUARD_VERIFIED（34/52/54/55/58/59/72/108，均绑定磁盘存在的真实 `#[test]`）、
1 ENCAPSULATION_PRIVATE_HELPER（56）。`COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE`
在机器上不可表达；自校验覆盖伪造测试引用、零证据 RUNTIME 状态、篡改独立报告。

## M. Sandbox / Crash Evidence Provenance

每条 TK 记录可回溯到 supervisor 自有 child handle、phase token、恢复子进程 RESULT 行与
sandbox 路径；PC 记录含独立进程 pid 与实际 flock 裁定；证据级别词汇
RUNTIME_PROCESS/RUNTIME_TERMINATION/RUNTIME_FAULT_INJECTION/RUNTIME_IN_PROCESS/NOT_RUN_ADMISSION_ONLY
不混合。受控 SIGKILL 全程标注为进程生命周期证据。

## N. Independent 176-case Oracle

`tools/kernel-local-writer-oracle.py`（stdlib，`python3 -I`）：A16 B20 C22 D20 E18 F18 G18
H16 I14 J14 = 176；RUNTIME 112、真实跨进程竞争 27、STRUCTURAL 61、EVIDENCE 3。
Expected 仅从 INV-P35-01..06 派生，不读取 Rust 输出；Actual 来自新鲜执行的 cargo test、
`spec-check export oracle-actual`（29 嵌入式判定）、24 PC 与 12 TK 记录、独立工件与源码事实。
14 类篡改（§6.4）自校验全部 FAIL-CLOSED；报告
`evidence/p35-logs/kernel-local-writer-oracle.json` failed=0、tamper_self_check=PASS。

## O. Draft Projections

8 份投影 + oracle 语料位于 `drafts/runtime-kernel-local-writer-closure/`，纯函数 producer、
无时钟/随机，重复 export 逐字节相等；统一携带 INTERNAL_DRAFT/NOT_WIRE_COMPATIBLE/
NOT_GOLDEN_FROZEN/freeze_eligibility=BLOCKED/ratified=false 与七字段合同；README 列明非声称。

## P. Frozen Surface / Gate Readiness

- Gate 27 `kernel-local-writer-closure` 三阶段 EXIT=0：模型合同 0 错误、嵌入式 oracle 29/29、
  Python 176/0、8 投影字节一致。
- 冻结面：14/22/13/5/11 opcode 族、ABI 775、Spec 74、Rules 531、P18–P34 投影/语料/门禁零改写；
  KLV 为纯新增 48 码（连续唯一），DLV/LCR/AUV 零重编号；Cargo.lock MD5 不变、无新依赖。
- 决定性机器字段实测：guardless 成功=0、冲突成功=0、coverage=COMPLETE、
  MSRV=DECLARED_AND_TESTED_ABOVE_MINIMUM、power_loss=UNVERIFIED、production=BLOCKED、release=RELEASE_BLOCKED。

## Q. Residual Risks

同 UID 敌对进程可直接 unlink/写文件（KLV-045 开放）；真实断电/宿主 fs 崩溃未实验（KLV-047）；
生产权威线性化、生产 durable backend、外部 exactly-once 全部 BLOCKED/UNVERIFIED；
file-lock 仅 Unix 语义；精确 rustc 1.89 未实测；咨询锁不提供强制访问控制。

## R. Historical Compatibility

P33/P34 测试与门禁在 P35 全量运行中零回归（语料 MD5、160/168 例计数保持）；
既有 26 门禁分派与 export 接口不变；旧 `commit` 符号保留但语义收窄为失败关闭，
无 ABI/线协议变更；治理四计数（ratified_decisions/field_closed/machine_registered/conformance_frozen）恒 0。

## S. Gate-27 Execution Record

```text
validate_kernel_local_writer errors = 0
embedded verdicts: total=29 failed=0 (RUNTIME 18 / STRUCTURAL 7 / EVIDENCE 4)
python oracle: 176 cases, failed=0, tamper PASS
projections: 8/8 byte-identical
kernel-local-writer-closure: EXIT=0
```

## T. Next-phase Inputs

1. 若未来要求敌对进程防护：需 OS 强制机制（MAC/能力），不能由 flock 演进。
2. 断电/宿主崩溃闭合需要受控块层实验环境与独立审批。
3. 生产线性化需 durable backend + provider 幂等合同（当前 provider_unknown_blocked）。
4. 精确 1.89 工具链可用后补测并把 MSRV 字段升级为 EXACT_VERSION_VERIFIED。
5. 历史 `/tmp` 残留的逐文件处置需单独批准；P35 不自动清理。
6. Gate 27 已纳入 `spec-check` 分派，后续 27 门禁 sweeps 必须保持全 EXIT=0。
