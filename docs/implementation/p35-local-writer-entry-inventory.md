# P35-LOCAL-WRITER-ENTRY-INVENTORY@1

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-EXECUTION@1 §3（P0-1 源码审计）。所有结论附 `file:line`，可独立复核。
> GAP 在形成可执行反例前标 SUSPECTED；反例落地后转 CONFIRMED（见同目录反例测试与 §4 处置）。

## 1. 审计符号与 14 属性

| entry_symbol | visibility | lock_ownership | lock_file_identity | state_owner | acquisition_boundary |
|---|---|---|---|---|---|
| `LocalSingleWriterGuard` | `pub struct`（`crash::writer`，经 `crash` re-export）；字段全私有 | 内存对象 + 一个 `PathBuf`，**不持有打开 fd**（writer.rs:292-296） | 仅路径字符串 `lock_path`，无 dev/inode | 调用方（oracle/测试编排层） | `acquire` 经 O_EXCL 原子建文件（writer.rs:327） |
| `WriterLockRecord` | `pub struct` 私有字段；`new/encode/decode` 公开 | 持久化身份记录，本身**不是**独占资格 | 记录内只有字符串身份，无 inode | 锁文件内容 | 构造器做字段合法性校验，不做互斥 |
| `LocalWriterEpoch` | `pub struct(u64)` 私有元组字段 | 单调纪元，非锁 | 无 | guard 记录 | `initial/from_u64/next`，溢出 fail-closed |
| `persist_lock`（私有） | 私有 `fn`（writer.rs:308） | `OpenOptions::create_new` = `O_CREAT\|O_EXCL`；**写完 sync 后立即 `drop(file)`**（writer.rs:317） | 建文件路径，不保留句柄 | — | 仅 O_EXCL 创建瞬间的内核原子性 |
| `LocalSingleWriterGuard::acquire` | `pub fn` | 失败时按 pid `/proc` 提示分类 held/stale（writer.rs:343-347） | 重读路径内容比对字符串 | — | 同 store 身份 + O_EXCL；异 store → LCR-034 |
| `supervised_takeover` | `pub fn`（writer.rs:359） | 需 `SupervisorExitEvidence(confirmed_exit=true)` | 比对 run/token/supervisor 字符串 | 新 record | 身份全过才 `remove_file` 再 `persist_lock` |
| `validate_commit` | `pub fn`（writer.rs:414） | **纯内存比对**，不触碰锁文件/fd | 无 | — | 仅校验入参 store/fence/revision |
| `LocalFileTransactionStorePrototype::commit`（P33） | `pub fn`（store.rs:325，经 `durable` re-export） | **签名无 guard 参数，全程无锁检查** | 无 | store 自身 | 仅预算/fault/`ensure_within` |
| `BarrierControlledTransactionStore::commit_barriered`（P34） | `pub fn`（crash/store.rs:212） | 要求 `guard: &LocalSingleWriterGuard`，但**仅入口调用一次** `validate_commit`（crash/store.rs:221） | 无 inode 复核 | store + 调用方 guard | 入口 fence；之后到指针发布无复校 |
| Commit Pointer 发布 | 模块私有 `fs::rename`（store.rs:415；crash/store.rs:300） | 不重新验证锁 | 无 | store | 命名空间原子替换 |
| `LocalCrashExperimentSupervisor` | `pub struct` 私有字段 | 管理子进程，**不持有 writer guard** | 经 run identity 绑定子进程 | 监督器 | 受控 kill 仅对自有 child |
| `evaluate_crash_admission` | `pub fn`（admission.rs:83） | 九检查准入，不建锁 | canonicalize 防穿越 | 准入记录 | Admitted 才允许终止实验 |

续表（release/退出/恢复/处置）：

| entry_symbol | commit_boundary | release_boundary | process_exit_behavior | stale_writer_behavior | recovery_source | release_reachability | test_reference | disposition |
|---|---|---|---|---|---|---|---|---|
| `LocalSingleWriterGuard` | 借 `&guard` 覆盖单次 `commit_barriered` 调用（借用期不 Drop），但无内核保证 | `release`/`Drop` 仅在内容匹配时 unlink（writer.rs:440-454） | SIGKILL 后 Drop 不运行，锁文件残留，靠 takeover 清除 | 旧 guard 内存对象仍可通过 `validate_commit`（无 fd 复校） | 不参与恢复 | 类型可见，构造仅经 acquire/takeover | oracle E 组、writer 单测 | **保留语义，P35 叠加内核 guard** |
| `WriterLockRecord` | 元数据 | unlink 时比对 | 残留供 takeover 解码 | 纪元字段驱动 LCR-033 | 锁文件**不得**作为恢复事实源（INV-P35-04） | 字段私有，decode 公开 | writer 单测 | 降级为持久身份/恢复元数据 |
| `LocalWriterEpoch` | 入口 fence | — | 持久在锁记录 | `epoch < persisted_fence` → LCR-033 | 快照 owner fence | 元组字段私有（probe 123 E0603） | KL-05/CA-08 | 保留，接入提交决策 |
| `persist_lock` | — | — | fd 立即关闭，无残留句柄 | — | — | 私有（probe 126 E0603） | acquire/takeover | 被内核 guard 取代为身份层 |
| `acquire` | — | — | pid 仅 `/proc` 提示，非授权 | held→LCR-031，stale→LCR-032 | — | 公开 | oracle 421/635/660… | 保留分类，新增内核冲突码 |
| `supervised_takeover` | — | remove→recreate 间存在 O_EXCL 竞争窗口 | 旧 writer 须 confirmed exit | 纪元严格 `next()` 不回退 | 不读锁推断事务 | 公开 | takeover 测试 | 补 inode/内核锁校验 |
| `validate_commit` | 一次性、可被绕过（P33 路径） | — | — | 入参驱动，不自证锁仍持有 | — | 公开 | writer.rs:685/729/746 | P35 改为持锁期强制复校 |
| P33 `commit` | **无锁边界** | — | — | 不检查 epoch | 指针 + 快照 | 公开 | dl 系列 | 文档标注非单写者路径；P35 新路径强制 guard |
| P34 `commit_barriered` | 入口一次 fence，发布前无复校（GAP-02） | — | — | 中途失锁不可见 | P33 `open` | 公开 | gate26 C/D 组 | 加入内核 guard + 发布前再校验 |
| Pointer 发布 | rename 原子但非锁操作 | — | — | — | 权威恢复入口 | 私有 | 崩溃窗口 8-10 | 纳入持锁校验后 |
| Supervisor | 不覆盖提交 | — | 受控 SIGKILL | 产出 `SupervisorExitEvidence` | — | 公开 | 27 终止 harness | 保留，接管证据源 |
| Admission | 实验准入非写锁 | — | — | — | — | 公开 | A 组 | 保留 |

## 2. GAP-P35-01 — 锁记录与真正排他锁的关系（SUSPECTED）

源码事实：`persist_lock` 的互斥仅来自 `create_new`（O_EXCL）建文件的**一瞬间**，fd 在 writer.rs:317 即关闭；
此后“锁”退化为路径存在性 + 文本内容。模块头注释自陈（writer.rs:13-17）：同 uid 进程可 unlink 锁或直写沙箱。
两个独立协作进程同时进入受保护提交的条件：进程 B `unlink writer.lock` 后再 `create_new` 成功，则 A 的内存 guard
与 B 的新 guard 并存；且 P33 `commit`（store.rs:325）根本不要求 guard，任一持 store 句柄者均可发布指针。
待反例：双进程/双 guard 并存可执行证明（KL-02/KL-16）。

## 3. GAP-P35-02 — 提交时 Lock 生命周期窗口（SUSPECTED）

`commit_barriered` 只在 crash/store.rs:221 入口调用一次 `validate_commit`，该函数（writer.rs:414-433）
纯比对入参，不读锁文件、不查 fd。入口成功后到 `fs::rename` 发布指针（crash/store.rs:300）之间，
锁被替换/丢失不会被检测；`&guard` 借用只阻止本线程 Drop，不阻止外部 unlink。即存在
“validate 成功 → 失去锁 → 指针仍发布”的窗口。待反例：持锁中途替换锁文件后提交仍成功（KL-07/KL-09）。

## 4. GAP-P35-03 — Lock File 替换及身份变化（SUSPECTED）

全部身份判断基于路径字符串与记录文本，无任何 `(dev, inode)` 打开对象校验。锁文件被 rename/unlink+create
替换后，guard 的 `lock_path` 仍指向同名新 inode；两个 writer 可分别在不同 inode 上完成 O_EXCL 创建却误以为
保护同一 store。`supervised_takeover` 的 remove（writer.rs:378）→ persist（writer.rs:390）之间也有第三方
`create_new` 插入窗口（该竞争会使 takeover fail-closed，但窗口客观存在）。待反例：异 inode 双锁（KL-07/KL-08）。

## 5. GAP-P35-04 — 进程退出后的接管一致性（SUSPECTED，部分已闭合）

已闭合部分：takeover 强制 `SupervisorExitEvidence(confirmed_exit)`、run/token/supervisor 三字符串匹配、
同 store、纪元严格递增（writer.rs:368-389）；`reopen` 从权威指针而非锁文件重建 generation
（crash/store.rs:136-157），符合 INV-P35-04 不据锁推断事务。
未闭合：pid 存活只是 `/proc` 提示（writer.rs:304），无内核/fd 级确认旧 writer 句柄已释放；
接管不验证锁 inode；store fence 的重读与锁身份未绑定。待反例/补强：KL-04 接管 + KL-15 fd 继承生命周期。

## 6. 审计处置原则

- 不据推测重写持久化后端；P33 快照 V0、九 verdict、指针协议、P34 屏障与九分类保持不动。
- 新增内核协作锁为**叠加层**：`WriterLockRecord` 降级为身份/恢复元数据，独占资格改由打开 fd 上的
  `flock(LOCK_EX)` 持有，guard 拥有 fd 并在 Drop 显式 unlock，提交边界内不释放。
- advisory 本质不变：结论上限是 `LOCAL_KERNEL_ASSISTED_COOPERATIVE_WRITER_EXCLUSION_VERIFIED`，
  不声称防同 uid 恶意进程（`HOSTILE_PROCESS_WRITE_PREVENTION` 保持 UNVERIFIED）。
