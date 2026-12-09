# P31-HISTORICAL-EVIDENCE-INVENTORY@1

> INTERNAL DRAFT / NON-NORMATIVE / NOT-GOLDEN-FROZEN
> 目的：满足 AF-PHASE-P31-CONTINUATION@1 §5.2——完整枚举 P18–P30 实际存在的
> oracle 与投影，而不是只校验“五份语料”。所有摘要、计数由脚本从磁盘读取，未手工
> 编造；检查结果来自第 23 门禁接入前后的 23/23 spec-check 全扫（见
> `evidence/p31-logs/04-all-23-gates.log`，全部 rc=0）。

## 1. 草稿投影目录（20 个，含 P31 自身）

每个 P22+ 目录统一为 10 文件（README + 8 `.draft.json` + 1 `*oracle.json`）；
更早目录文件数不同。摘要为该目录 oracle 语料的 MD5 前 12 位。

| 阶段 | 目录 | 文件数 | 生成器 | 案例数 | oracle MD5(前12) | 检查 |
|---|---|---:|---|---:|---|---|
| P13 | runtime-canonical-material | 4 | tools/draft-canonical-oracle.py | 9 | 2aeb4faf5063 | rc=0 |
| P14 | runtime-decision-review | 5 | （内嵌 Rust oracle，无独立 py/json） | — | — | rc=0 |
| P15 | runtime-schema-closure | 7 | tools/schema-closure-oracle.py | 53 | b733052efd5d | rc=0 |
| P16 | runtime-contract-alignment | 7 | tools/contract-alignment-oracle.py | 43 | cc8bef9cff75 | rc=0 |
| P17 | runtime-lockgraph-preflight | 9 | tools/lockgraph-preflight-oracle.py | 55 | 86406134e424 | rc=0 |
| P18 | runtime-audit-evidence | 10 | tools/audit-integrity-oracle.py | 44 | 662ca8c229e0 | rc=0 |
| P19 | runtime-audit-hardening | 10 | tools/audit-hardening-oracle.py | 36 | 829ef3fbd114 | rc=0 |
| P20 | runtime-audit-proof-binding | 10 | tools/audit-proof-binding-oracle.py | 68 | c9ae8ef25ee2 | rc=0 |
| P21 | runtime-mandatory-security-gate | 10 | tools/mandatory-security-gate-oracle.py | 70 | 1356d7d48ea6 | rc=0 |
| P22 | runtime-commitment-permit-closure | 10 | tools/commitment-permit-closure-oracle.py | 74 | 973a7f474cd1 | rc=0 |
| P23 | runtime-store-authority-durable-preflight | 10 | tools/store-authority-durable-decision-oracle.py | 74 | a83a56ce1fea | rc=0 |
| P24 | runtime-authority-enforcement-transaction | 10 | tools/authority-enforcement-transaction-oracle.py | 76 | ca8537c467e2 | rc=0 |
| P25 | runtime-authority-freshness-repair-transaction | 10 | tools/authority-freshness-repair-transaction-oracle.py | 90 | 9a3382e86a22 | rc=0 |
| P26 | runtime-execution-security-closure | 10 | tools/execution-security-closure-oracle.py | 100 | 89d8ed868593 | rc=0 |
| P27 | runtime-trusted-boundary-transaction | 10 | tools/trusted-boundary-transaction-oracle.py | 112 | 463621cee060 | rc=0 |
| P28 | runtime-protected-append-binding-closure | 10 | protected-append-binding-closure-oracle.py | 120 | 60c846544747 | rc=0 |
| P29 | runtime-capability-domain-consumption | 10 | capability-domain-consumption-oracle.py | 128 | c29c122f8213 | rc=0 |
| P30 | runtime-transaction-integrity-recovery | 10 | transaction-integrity-recovery-oracle.py | 136 | bf6b45711409 | rc=0 |
| P11/12 | runtime-plan-journal | 6 | （内嵌 Rust，无独立 oracle json） | — | — | rc=0 |
| **P31** | **runtime-release-transaction-authority** | **10** | **release-transaction-authority-oracle.py** | **144** | **0f1c3eb3c2a9** | **rc=0** |

## 2. 矩阵源文件（P24–P31，af-audit-runtime/src）

| 阶段 | 源文件 | 故障/威胁维度 |
|---|---|---|
| P24 | p24_matrix.rs | AEV 行 |
| P25 | p25_matrix.rs | FTV 行 |
| P26 | p26_matrix.rs | ECV 行 |
| P27 | p27_matrix.rs | TBV 行 |
| P28 | p28_matrix.rs | PAV 行 |
| P29 | p29_matrix.rs | PCV 行 |
| P30 | p30_matrix.rs | 32 故障 / 20 威胁（TIV） |
| P31 | p31_matrix.rs | 32 故障 / 20 威胁（LIV），全部 MODEL_VERIFIED |

矩阵命名的测试仅 P27–P29 有同名 `tests/pNN_matrix.rs`；P24–P26 与 P30/P31 由主题
测试与门禁 oracle 覆盖，不存在同名测试文件（与 P30 结论一致，未假设每阶段都有）。

## 3. 独立 oracle 脚本盘点

`tools/*oracle*.py` 共 **22** 个：上表 18 个阶段 oracle（P13–P30，其中 P14/P11-12
为内嵌）外加 3 个 Portable/D9 时代生成器
（`portable_proof_python_oracle.py`、
`gen-portable-d9-control-full-oracle.py`、
`gen-portable-d9-recovery-full-oracle.py`）以及本阶段
`release-transaction-authority-oracle.py`。全部仅用标准库，`python3 -I` 可复现。

## 4. “五份语料”说法的纠正

P30 终端 Manifest 只列了 5 个历史语料 MD5（实为 P22/P23/P24/P28/P29 的一个无文档
子集，选择规则缺失）。本清单枚举全部 19 个历史投影目录（P11/12–P30）与全部 oracle，
不再以五份代替全量；P31 未修改任何历史 oracle/投影，23 门禁中的前 22 个保持 rc=0
即为不回归证据。

## 5. 冻结面确认

22 journal events / 11 runtime commands / 13 opcodes / 5 decisions、14 HashV1 域、
ABI 775、Specifications 74、Rules 531 在 P31 前后均由各门禁与
`crates/af-spec/src/opcodes.rs` 常量断言，未发生变化；治理四计数保持 0。
