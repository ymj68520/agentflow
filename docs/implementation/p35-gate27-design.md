# Gate 27 `kernel-local-writer-closure` 设计与机器字段来源

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN
> 对应 AF-PHASE-P35-FINAL-CONTINUATION@1 §5。
> 代码：`crates/af-spec/src/runtime_kernel_local_writer/{mod,oracle,projection}.rs`
> 接线：`crates/af-spec/src/bin/spec-check.rs`（`kernel-local-writer-closure [export]`）。

## 1. 三阶段结构（§5.4）

| 阶段 | 执行内容 | 失败处置 |
|---|---|---|
| 1 模型/实现合同 | `validate_kernel_local_writer(root)`：KLV 48 连续唯一、F48/T28 维度与纯 KLV 诊断、KLV-045..048 稳定码、冻结面（14/22/13/5/11）、MSRV 真实声明与零 allow | 返回 String 错误列表，非空即 FAILURE |
| 2 Oracle 比对 | 嵌入式 Rust oracle 29 条判定（7 结构 / 18 真实运行时 / 4 独立证据工件）+ 消费 176-case 独立 Python oracle 的 JSON 报告（E-04），不重新生成 Expected | 任一 verdict 失败即 FAILURE 并打印 case_id+detail |
| 3 Draft 字节比对 | 8 份 projection producer 与 `docs/implementation/drafts/runtime-kernel-local-writer-closure/*.draft.json` 逐字节比较 | 缺失/漂移即 FAILURE |

门禁可以真实报告 PARTIAL（当前即如此），但不会输出完整安全闭包：
阶段 2 的 E-01/E-02/E-04 在 144 探针与 176 oracle 落地前保持失败。

## 2. §5.3 决定性字段的来源（无硬编码成功值）

| 字段 | 驱动 verdict | 事实来源 |
|---|---|---|
| `guardless_protected_commit_success_entries` | R-02 | 真实调用旧 `commit()`，统计 SUCCESS_ENTRY（恒为 0，错误必须是 DLV-006 且无 pointer） |
| `kernel_guard_required_for_success` | R-01 + R-02 | 持锁提交成功 gen-1 与无锁失败同时成立 |
| `released_guard_cannot_commit` | R-03 | `release()` 后提交失败且 `validate_commit` 返回 LockDescriptorNotHeld |
| `lock_identity_checked_at_commit` | R-04 + R-07 | foreign store KLV-018、替换 lock inode 后 DLV-006 |
| `writer_epoch_fence_checked` | R-05 | fence 9 vs epoch 1 → KLV-017 |
| `pointer_revision_checked` | R-06 | expected/current 不一致 → KLV-019/020 |
| `two_writer_success_conflicts` | R-08 | 第二描述符 try_lock 必须 KernelLockContended，CONFLICTING_SUCCESS 计数 |
| `ack_unknown_not_inferred_not_applied` | R-15 | AckLoss + PUBLISHED_ACK_UNKNOWN + LCR 拒绝推断 |
| `independent_release_probe_coverage` | E-01/E-02 | 读取两个独立 JSON 报告；COMPLETE 仅当 total=144、verified=total、env=0、语义映射齐全 |
| `msrv_contract` | S-06 + S-07 | 实测 Cargo.toml `rust-version="1.89"` 且 src 树零 `incompatible_msrv` |
| `power_loss_durability` | 常量字符串 `UNVERIFIED` | 治理非声称（无实验可翻转） |
| `production_authority_linearization` | 常量 `BLOCKED` | 同上 |
| `release_readiness` | 常量 `RELEASE_BLOCKED` | 同上 |

## 3. 嵌入式 Oracle 的 29 条判定

- STRUCTURAL（7）：S-01 KLV 注册表、S-02 矩阵维度、S-03 治理码、S-04 冻结面、
  S-06 MSRV 声明、S-07 零 allow、S-08 依赖集合（af-core/sha2/hex，无新依赖）。
- RUNTIME（18）：R-01..R-18 全部在 `target/p35-gate-sandbox/kernel-gate-<n>/`
  执行真实文件/锁/恢复/清理操作，每条断言独立行为，不用一个操作拆多条凑数。
- EVIDENCE（4）：E-01 独立探针报告、E-02 语义覆盖报告、E-03 12 份 TK 18 字段记录、
  E-04 Python 176 oracle 报告。工件缺失即失败，不静默跳过。

## 4. 与独立 Python Oracle 的关系

Rust 门禁不生成 Python Expected：`tools/kernel-local-writer-oracle.py` 从
INV-P35-01..06 独立产生 Expected，Rust Actual 来自真实实现，其 JSON 报告被 E-04
按 `total=176 / failed=0 / runtime≥112 / process≥24 / tamper_self_check=PASS` 校验。
两者任一被篡改都会在各自自校验或 E-04 失败关闭。

## 5. 最终状态（Step 6-8 关闭后实测）

```text
model validation errors: 0
oracle verdicts: total=29 failed=0 runtime=18 evidence=4 structural=7
  E-01: 144/144 independent, env=0          COMPLETE
  E-02: 144 mappings, runtime-backed=13     COMPLETE
  E-03: 12 takeover records, 18 fields      COMPLETE
  E-04: 176/0 python oracle, tamper PASS    COMPLETE
projection phase: 8/8 byte-identical
kernel-local-writer-closure: EXIT=0
```

机器字段实测：guardless 成功条目=0、两写者冲突成功=0、四类 fence/身份/ACK 布尔全 true、
probe 覆盖 COMPLETE、MSRV=DECLARED_AND_TESTED_ABOVE_MINIMUM、power-loss=UNVERIFIED、
production=BLOCKED、release=RELEASE_BLOCKED。af-spec 全量测试通过、clippy 零警告；
既有 26 门禁分派不受影响。
