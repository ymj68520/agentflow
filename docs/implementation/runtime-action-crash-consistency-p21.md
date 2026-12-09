# P21 崩溃一致性与恢复模型（C01–C18）

> **文档编号**：AF-CRASH-CONSISTENCY-P21@1
> **日期**：2026-11-06
> **机器投影**：`crash-atomicity.draft.json`
> **真实测试**：`tests/admission_atomicity.rs`（10）、oracle E/F 组（18）
> **纪律**：缺证据时 fail-closed；任何故障都不默认 NOT_APPLIED。

## 1. 故障点与恢复分类（任务 §10.1/10.2）

| 故障 | 窗口 | 分类 | 诊断 | 可幂等重投 |
|---|---|---|---|---|
| C01 | proof 通过、未登记消费 | KNOWN_NOT_STARTED | MGV-002 | 是 |
| C02 | 消费已登记、admission 未完成 | ADMISSION_INCOMPLETE | MGV-009 | 否 |
| C03 | admission 成功、状态未更新 | ADMISSION_INCOMPLETE | MGV-010 | 否 |
| C04 | 状态更新成功、ACK 丢失 | START_COMMITTED_IN_MODEL | MGV-013 | 是（查询而非重试） |
| C05 | binding 建立、append 未完成 | KNOWN_NOT_STARTED | MGV-006 | 是 |
| C06 | append 完成、提交前崩溃 | KNOWN_NOT_STARTED | MGV-013 | 是（STAGED 非提交） |
| C07 | commit 完成、witness 未签发 | START_COMMITTED_IN_MODEL | MGV-008 | 是（由 fact 重派生） |
| C08 | witness 已签发、未准入 | ADMISSION_INCOMPLETE | MGV-010 | 否 |
| C09 | start 确认、外部结果未知 | OUTCOME_UNKNOWN | MGV-012 | 否 |
| C10 | 同 action 并发竞争 | RECONCILIATION_REQUIRED | MGV-009 | 否（CAS 单胜） |
| C11 | 同 action 不同 intent 并发 | BLOCKED_UNTRUSTED | MGV-007 | 否 |
| C12 | admission 中间 owner 接管 | AUTHORITY_REVALIDATION | MGV-011 | 否 |
| C13 | stale owner 提交 | AUTHORITY_REVALIDATION | MGV-011 | 否 |
| C14 | 恢复缺 proof 消费状态 | BLOCKED_UNTRUSTED | MGV-014 | 否 |
| C15 | 恢复缺启动状态 | BLOCKED_UNTRUSTED | MGV-014 | 否 |
| C16 | UNKNOWN 下新 delivery | OUTCOME_UNKNOWN | MGV-012 | 否（同逻辑 track） |
| C17 | 已提交记录事后重绑定 | BLOCKED_UNTRUSTED | MGV-007 | 否 |
| C18 | 新 owner 用旧 witness | AUTHORITY_REVALIDATION | MGV-011 | 否 |

## 2. 恢复规则（任务 §10.3 边界）

- ACK 丢失 ≠ 未执行：C04/C07 走已提交状态查询，禁止二次启动；
- 新 delivery id 不创造新逻辑 action（C16）；
- owner 接管不清除 UNKNOWN、不继承旧 permit/witness（C12/C18）；
- 无状态证据时 BLOCKED_UNTRUSTED_RECOVERY_STATE，禁止推断 NOT_APPLIED；
- 全部判定为纯函数 `evaluate_recovery`，确定性可复现，无睡眠/随机/网络。

## 3. 与 P19/P20 故障矩阵的关系

P18 `F01-F18`、P19 `P19-F01..F16`、P20 `P20-F01..F16` 全部保留零改动；
P21 新增 `P21-C01..C18` 聚焦“准入事务窗口”，与历史 id 零碰撞；
威胁矩阵 `P21-T01..T16` 为每个攻击面给出 mitigation、test_reference 与残余风险。

## 4. 不可防御能力（显式声明）

进程内任意代码执行、同时控制本地状态与可信引用的攻击者超出模型边界；
跨进程恢复正确性、外部效果 exactly-once 在无 durable backend 时不可证明。
