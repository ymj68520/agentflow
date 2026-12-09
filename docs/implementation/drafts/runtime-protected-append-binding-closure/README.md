# runtime-protected-append-binding-closure（P28 第 20 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN

## 1. 目录内容

| 文件 | 来源 | 说明 |
|---|---|---|
| `protected-append-binding-closure-oracle.json` | `tools/protected-append-binding-closure-oracle.py`（Python stdlib 独立生成） | 120 个独立期望裁定（A–J 十组），全部 `freeze_eligibility=BLOCKED` |
| `protected-permit-provenance.draft.json` | `spec-check protected-append-binding-closure export …` | permit 来源、密封绑定、PAV-001..007 |
| `protected-entry-surfaces.draft.json` | 同上 | 全部受保护入口闭包与 28/20 矩阵计数 |
| `operation-binding.draft.json` | 同上 | 三类操作、跨类别/stream/proof 绑定、PAV-008..013 |
| `full-binding-commit.draft.json` | 同上 | Encoding vs Authorization Binding、PAV-014..020 |
| `commit-witness-admission.draft.json` | 同上 | 七事实平面、PAV-021..025 |
| `recovery-facts.draft.json` | 同上 | ACK/UNKNOWN/VOLATILE 恢复纪律 |
| `durable-readiness.draft.json` | 同上 | PARTIAL 裁定、emergency_ro 历史、PAV-026..028 |
| `approval-readiness.draft.json` | 同上 | 九项允许/九项禁止成熟度声明、PAV-029/030、RELEASE_BLOCKED |

## 2. 独立性与防篡改

- 期望裁定仅依据 P28 五条不变量与 PAV-001..030 词汇推导，不读取任何 Rust 输出；
- 生成器名称被门禁精确固定为 `protected-append-binding-closure-oracle.py`；
- `status_markers` 缺项、出现 `GOLDEN_FROZEN`、来源字段替换均导致 PAV-030 失败；
- 全部 case 为实验字节，不进入 wire/golden 规范。

## 3. 复现

```bash
python3 -I tools/protected-append-binding-closure-oracle.py
cargo build --locked --offline -j 1 -p af-spec --bin spec-check
./target/debug/spec-check protected-append-binding-closure
```

门禁同时执行：模型结构校验（0 错误）、120 oracle 裁定（0 失败）、8 个投影字节比对。
