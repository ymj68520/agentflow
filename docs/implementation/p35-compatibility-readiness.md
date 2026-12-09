# P35 兼容性与真实 MSRV 合同（Compatibility / MSRV Readiness）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-CONTINUATION@1 §3（P0-4）。结论来自现场命令，不用 lint 抑制冒充兼容性。

## 1. 声明层级（cargo metadata 实测）

| 范围 | rust-version | 实测命令 |
|---|---|---|
| workspace（`Cargo.toml`） | **1.85** | `cargo metadata` |
| `af-audit-runtime` | **1.89** | `cargo metadata` → `rust_version: 1.89` |
| `af-core` / `af-spec` 及其余 crate | 1.85（继承 workspace） | `cargo metadata` |
| 实际构建编译器 | **rustc 1.96.1**（钉版，active default） | `rustc --version` |
| 额外已装工具链 | 1.92.0 | `rustup toolchain list` |

## 2. 为何只有 af-audit-runtime 提升到 1.89

`std::fs::File::try_lock()/lock()/try_lock_shared()/unlock()`（file_lock 特性）在 **Rust 1.89.0 稳定**，
P35 的内核协作锁（`LocalKernelWriterGuard`、`p35-lock-child`）必须使用它。全仓审计确认：

- 1.89 文件锁 API 的使用**仅限** `af-audit-runtime`（`src/kernel_writer/mod.rs`、`src/bin/p35_lock_child.rs`、
  经 `durable/crash/child.rs` 与 `durable/store.rs` 间接调用）。
- `af-demo`、`af-portable` 等出现的 `.lock()` 是 `std::sync::Mutex/RwLock`，不依赖 file_lock，故保持 1.85。
- 不引入任何新外部依赖；`Cargo.lock` 内容 MD5 保持 `bb48df4897a17ca3d2281e303f6250f0`（实测未变）。

## 3. 不接受 `CLIPPY_OK ⇒ MSRV_COMPATIBLE`

早期本地检查曾用 `#![allow(clippy::incompatible_msrv)]` 让 1.85 声明下的 1.89 API 通过 clippy。
该抑制**不是兼容性证明**，已全部移除（`grep incompatible_msrv crates/` 现为空），改为在使用方 crate
真实声明 `rust-version = "1.89"`。机器校验口径：

1. `cargo metadata` 中 af-audit-runtime 的 `rust_version` 必须等于 `1.89`，不得为 `1.85`；
2. 源码中不得出现 `clippy::incompatible_msrv` 的 allow；
3. 使用 file_lock 的文件所在 crate 必须是声明 1.89 的那个 crate。

## 4. 提升 MSRV 激活的 lint 及正当修复

把 af-audit-runtime 提到 1.89 后，clippy 在历史代码激活 13 处 `collapsible_if`（let-chain 在更新下限可用）。
按 §3.1 要求**逐条做行为保持的折叠**，未整体关闭任何 lint：

- 历史文件：`action.rs`、`repair_transaction.rs`、`store_authority.rs`、`transaction.rs`、
  `durable/store.rs`、`durable/crash/cleanup.rs`、`durable/crash/writer.rs`（多处）；
- 新文件：`kernel_writer/mod.rs`。
- 全部改写为 `if let … && … {}` let-chain，无逻辑分支变化；af-audit-runtime 637 测试全过、工作区 clippy 零警告。

## 5. 最低版本实测范围（诚实标注）

- 本机**未安装 1.89 工具链**，且不联网安装（授权约束）。因此 1.89 这个**精确下限未在本机执行**。
- 已用已装的 **1.92.0**（高于下限、低于钉版）执行 `cargo +1.92.0 check -p af-audit-runtime`，编译通过；
  钉版 **1.96.1** 下 `cargo clippy --workspace --all-targets --all-features -D warnings` 与全量测试通过。
- 结论：**声明层合同成立**（crate 真实声明 1.89，且在 1.92.0/1.96.1 实测可编译）；
  “精确 1.89 可编译”属于声明推断而非本机实测，待具备 1.89 工具链的环境补证，不得在报告中写成已实测。

## 6. 不变项

工作区其余 crate 与全部冻结面维持：22 journal events / 11 commands / 13 opcodes / 5 internal decisions /
14 HashV1 domains / ABI 775 / Spec 74 / Rules 531；历史诊断不重编号；治理四计数 0；RELEASE_BLOCKED。
