# P35 沙箱所有权与清理合同（Sandbox Ownership / Cleanup Contract）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-FINAL-CONTINUATION@1 §4。
> 测试源：`crates/af-audit-runtime/tests/p35_sandbox_cleanup.rs`（CU-01..08，8 项全绿）。
> `/tmp` 清点：`docs/implementation/evidence/p35-logs/15-tmp-inventory.txt`（只读，零删除）。

## 1. 沙箱根与所有权

P35 全部新实验只使用三个 target 内根目录，run id 唯一且先清后建：

| 根 | 用途 | 所有者标记 |
|---|---|---|
| `target/p35-local-writer/<run-id>/` | SC/KL/CL/TK 写者实验 | `p33.owner` / `p34.owner` |
| `target/p35-gate-sandbox/<run-id>/` | CU 清理合同实验 | 同上 |
| `target/p35-probe-sandbox/<run-id>/` | 独立编译探针（verify-independent.py） | 独立 scratch crate |

所有权链：`admit()` 写 owner marker 并校验既有 marker；清理函数只认 marker，
不认路径名称。任何 marker 不匹配都失败关闭，不做任何删除。

## 2. CU-01..08 逐项裁定

| Case | 合同要求 | 实测 | 诊断 |
|---|---|---|---|
| CU-01 | 当前 run 正常清理、可重复 | `safe_cleanup` 删除自有 gen/tmp；`crash_safe_cleanup` 报告 removed，二次调用为空操作成功 | 正常 Ok |
| CU-02 | foreign owner marker 拒绝清理 | 两条清理入口均拒绝，文件原样保留 | DLV-004 `SandboxOwnerMismatch` / LCR-039 `CleanupUnknownOwnerRejected` |
| CU-03 | 未知文件拒绝扩大清理 | 未登记的 gen-9 进入 `orphan_generations_preserved`；根目录未知文件完全不在清理范围 | LCR 保留语义 + 产物分类 |
| CU-04 | writer 仍持锁时拒绝清理 | 真实持有 `LocalKernelWriterGuard` 时 `writer_active=true` 被拒；解锁后成功 | LCR-040 `CleanupWhileWriterActiveRejected` |
| CU-05 | 仍有活跃子进程时拒绝清理 | p35-lock-child 存活（`try_wait=None`）时拒绝；EOF+wait 回收后成功 | LCR-040 |
| CU-06 | 符号链接逃逸拒绝 | tmp 内指向沙箱外的 symlink 被 `ensure_within` 拦截，外部 sentinel 字节不变 | DLV-003 `SandboxSymlinkEscape` |
| CU-07 | 失败后保留诊断元数据 | `recovery_unknown=true` 时拒绝清理，gen/tmp 证据全部保留 | LCR-042 `CleanupUnknownEvidencePreserved` |
| CU-08 | 重复清理不删除其他 run | run A 清理两次，run B 的 gen-1 始终存在 | 作用域隔离 |

## 3. KLV-039..044 的诚实映射

`KernelLocalWriterViolation` 的清理族（KLV-039..044）是声明性诊断词汇；
实际运行时执法由 DLV/LCR 的稳定码承担。`p35_matrix.rs` 已如实区分证据级别：

- KLV-040/043 等绑定到 `dl10_foreign_owner_cleanup_rejected` 等真实 LOCAL_FILE_IO 测试；
- KLV-041/042 标注 STRUCTURAL（清理顺序/join 合同），本步 CU-04/05/07 补齐了
  对应的运行时拒绝证据，但不把结构断言冒充为额外执行结果。

## 4. `/tmp` 历史残留处置（只清点，不删除）

`15-tmp-inventory.txt` 记录三组事实：

1. **历史阶段沙箱**：123 个 `/tmp/af-spec-p11..p34-*`（含 1 个 area-test），
   属 P11–P34 历史产物。按合同仅登记归属，**不做名称匹配的批量删除**。
2. **P35 测试沙箱泄漏**：`/tmp/af-spec-p35-*` = **0**。全部 P35 测试沙箱可在
   `target/p35-local-writer|p35-gate-sandbox|p35-probe-sandbox` 下追踪。
3. **操作员临时文件**：17 个 `/tmp/p35-*.log/.sh/.json` 与 1 个 lock-probe 目录，
   是早期 P35 shell 会话的手动重定向产物。源码审计（grep `crates/`、`tools/`）
   确认无任何测试/工具写入这些路径（`durable_prototype.rs:858` 的 `/tmp` 字符串
   是永不创建的描述性标签）。它们保留待逐文件明确批准，测试不引用它们。

## 5. 子进程与 Guard 退出合同

- p35-lock-child / p34-crash-child 均由测试 supervisor 自有 handle 管理，
  每个 CU/TK 测试在结束前 `wait()` 回收（CU-05 显式断言生命周期）。
- `LocalKernelWriterGuard::Drop` 释放 flock；CU-04 解锁后同一沙箱立即可清理，
  证明 guard 生命周期与清理顺序一致。
- 独立编译临时文件全部位于 `target/p35-probe-sandbox/isolated`，
  共享 CARGO_TARGET_DIR，可整体追踪，仓库探针源不被修改。
