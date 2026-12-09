# runtime-trusted-boundary-transaction（P27 第 19 门禁投影）

> INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN

## 1. 目录内容

| 文件 | 来源 | 说明 |
|---|---|---|
| `trusted-boundary-transaction-oracle.json` | `tools/trusted-boundary-transaction-oracle.py`（Python stdlib 独立生成） | 112 个独立期望裁定（A–J 十组），全部 `freeze_eligibility=BLOCKED` |
| `authority-provenance.draft.json` | `spec-check trusted-boundary-transaction export authority-provenance` | 四级来源、密封类型、TBV-001..007 |
| `commit-authority-boundary.draft.json` | `… export commit-authority-boundary` | 提交点 guard 顺序、TBV-008..012 |
| `repair-transaction-identity.draft.json` | `… export repair-transaction-identity` | 统一 ledger/身份/索引、TBV-013..018 |
| `repair-ledger-ownership.draft.json` | `… export repair-ledger-ownership` | 单一聚合 swap、受保护类别与 permit |
| `canonical-precommit.draft.json` | `… export canonical-precommit` | ModelCommitFact 之前的 canonical 门、TBV-019..023 |
| `security-fact-separation.draft.json` | `… export security-fact-separation` | 七事实平面、TBV-024..026 |
| `durable-prototype-admission.draft.json` | `… export durable-prototype-admission` | 六态证据标签、PARTIAL 裁定、TBV-027 |
| `approval-readiness.draft.json` | `… export approval-readiness` | 允许/禁止成熟度声明、TBV-028、RELEASE_BLOCKED |

## 2. 独立性与防篡改

- 期望裁定只依据 P27 四条不变量与 TBV-001..028 词汇定义推导，不读取任何 Rust 输出；
- 生成器名称被门禁精确固定为 `trusted-boundary-transaction-oracle.py`；
- `status_markers` 缺项、出现 `GOLDEN_FROZEN`、来源字段被替换均导致 `TBV-028` 失败；
- corpus 中每个 case 都是实验字节，不进入 wire/golden 规范。

## 3. 复现

```bash
python3 -I tools/trusted-boundary-transaction-oracle.py
cargo build --locked --offline -j 1 -p af-spec --bin spec-check
./target/debug/spec-check trusted-boundary-transaction
```

门禁同时执行：模型结构校验（0 错误）、112 oracle 裁定（0 失败）、8 个投影字节比对。
