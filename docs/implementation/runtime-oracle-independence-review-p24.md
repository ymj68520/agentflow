# P24 Oracle 独立性审计（INV-P24-04，spec §9）

> **文档编号**：AF-ORACLE-INDEPENDENCE-P24@1
> **日期**：2026-11-07
> **机器投影**：`oracle-independence.draft.json`
> **真实测试**：`af-spec/tests/authority_enforcement_transaction.rs`
> （tamper/provenance/golden/marker 负例）、76-case 独立 oracle
> **纪律**：期望由不变量独立推导；禁止把 Rust actual 反向拟合为期望。

## 1. 证据可用性声明

P23 实施过程中六处 runner/期望调整发生在未提交的工作区文件中，调整前的
原始 expected 与原始日志没有任何检查点留存。按 spec §9.4，本审计不虚构
原始不一致证据：所有条目统一标注
`ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE`，并依据当前源码、设计不变量与
稳定词汇重新构造独立依据，与“原始日志复盘”明确分开。

## 2. 六项审计条目（P23-ORACLE-REVIEW-01..06）

| Review | Case | 根因分类 | 当前期望 | 独立依据 |
|---|---|---|---|---|
| 01 | CMT-08 | RUST_IMPLEMENTATION_DEFECT | `""`（无代码） | 空可选字段不产生诊断；runner 不得造 CPC-001 |
| 02 | SID-02 | TEST_RUNNER_MAPPING_DEFECT | SAV-001 | 仅标签身份永远到不了 ownership-verified |
| 03 | SID-03 | TEST_RUNNER_MAPPING_DEFECT | SAV-001 | 调用方自供身份无 registry 绑定即标签冒认 |
| 04 | SID-09 | TEST_RUNNER_MAPPING_DEFECT | SAV-004 | 呈现 generation 与绑定 generation 不同即过期 |
| 05 | LED-02 | RUST_IMPLEMENTATION_DEFECT | CPC-007 | 任意 store 已消费过的 permit 再消费是双重消费 |
| 06 | DB-04 | DESIGN_RULE_AMBIGUITY | SAV-019 | 超出模型证据的 durable 主张必须被拒，不是成功 |

根因分类词汇（5 类）：`RUST_IMPLEMENTATION_DEFECT`、
`ORACLE_EXPECTATION_DEFECT`、`TEST_RUNNER_MAPPING_DEFECT`、
`DESIGN_RULE_AMBIGUITY`、`INSUFFICIENT_EVIDENCE`。

## 3. 防共同错误机制（spec §9.5/§9.6）

1. Python 期望由阶段不变量与 AEV/SAV/CPC/MGV 词汇独立推导，
   `generator_implementation` 必须是
   `tools/authority-enforcement-transaction-oracle.py`，出现
   `rust`/`af-spec` 字样即 AEV-016 拒绝；
2. corpus 必须带四个 status markers，出现 `GOLDEN_FROZEN` 直接拒绝，
   `freeze_eligibility` 恒为 `BLOCKED`；
3. Rust runner 逐 check 独立执行真实模型代码，再与期望比对；
4. 篡改负例：改 expected（F-03）必失败、改 provenance 得 AEV-016、
   加 GOLDEN_FROZEN 得 AEV-016、删 marker 得 AEV-015；
5. AEV-015（无独立依据）与 AEV-016（backfit actual）作为显式诊断进入
   词汇表与投影，防止“两边一起错也算通过”。

## 4. 独立 oracle 规模

76 case，实验组 A–I 计数：A10/B8/C10/D10/E6/F10/G8/H6/I8；
门禁输出 `oracle verdicts: total=76 failed=0`。
