# P21 强制门禁兼容性与成熟度纪律

> **文档编号**：AF-MANDATORY-COMPAT-P21@1
> **日期**：2026-11-06
> **机器投影**：`approval-readiness.draft.json`、`cross-plane-enforcement.draft.json`
> **真实测试**：全工作区 1505 passed/0 failed、release probe PASS、70-case 独立 oracle
> **纪律**：破坏性收紧仅限内部未发布 crate；历史投影不静默改写。

## 1. 八维兼容性

| 维度 | P21 影响 |
|---|---|
| Existing Internal Behavior | `request_start`/`pre_action_durable` 收紧为 permit 必需；调用方全部迁移 |
| Public Reachable Behavior | 无公开 wire API；release 依赖方面向密封 permit，伪造路径 E0616/E0599/E0308 |
| Test-only Behavior | fault_injection/records_mut_internal 仍 cfg(test) 隔离；新增 compile_fail doctest 2 个（累计 8） |
| Digest Identity | 仍仅 `INTERNAL_AUDIT_SHA256_DRAFT`；14 HashV1 domain 零变化；pre-commit 承诺复用 P18 帧 |
| Replay Semantics | UNKNOWN 仍禁止盲重试（MGV-012 承接 AHV-009 语义）；audit 不进 reducer |
| Wire Encoding | 无 AFIDL/ABI；22/11/13/5 冻结词汇零修改 |
| Historical Recovery | P18/P19/P20 投影字节不动；P19 语料经显式 MGV→AHV 映射层继续通过 |
| Future Compatibility Edge | durable backend、跨进程权威存储、provider 幂等合同均需独立授权与版本化兼容边 |

## 2. 允许与禁止的成熟度声称（任务 §22.1）

允许（有实证，投影 allowed_claims）：

- `MANDATORY_ADMISSION_API_MODEL_VERIFIED`（唯一 permit 源 + 16 入口清单）；
- `PRECOMMIT_BINDING_MODEL_VERIFIED`（承诺进 record digest，9 项 precommit 测试）；
- `POSTCOMMIT_REBINDING_REJECTED`（MGV-007 全反例覆盖）；
- `SINGLE_PROCESS_ADMISSION_ATOMICITY_VERIFIED`（CAS 单胜者，C01-C18）；
- `CRASH_RECOVERY_INVARIANT_VERIFIED`（18 故障点确定性恢复）；
- `RELEASE_SECURITY_SURFACE_TESTED`（probe 14 错误、7 类性质）。

禁止（forbidden_claims，无构造路径）：
`PRODUCTION_DURABLE_ATOMICITY_VERIFIED`、`PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED`、
`EXTERNAL_EXACTLY_ONCE_VERIFIED`、`CRYPTOGRAPHIC_ANCHOR_VERIFIED`、
`PRODUCTION_SECURITY_CONFORMANCE_VERIFIED`、`RUNTIME_WIRE_FROZEN`。

## 3. 十二门分层（任务 §20.2 实测）

1. Static Specification：13 个 spec-check 全 EXIT=0；
2. Mandatory API：MGV 模型 0 错误、21 码完整；
3. PreCommit Binding：完整性 + 承诺链验证；
4. Commit Witness：bound witness 与 fact/record/binding 三方核对；
5. Atomicity Model：CAS/transition store 一致性；
6. Crash Safety：C01-C18 + 16 威胁；
7. Release Probe：allowed 构建、denied 七类错误性质、环境错误拒收；
8. Independent Oracle：70/70，stdlib 独立生成、再生 md5 一致、6 篡改负例；
9. Cargo Workspace：fmt/clippy -D warnings/1505 测试；
10. guardian/cgroup：未运行（无授权，阻断保持）；
11. Durable Backend：无构造路径；
12. Production Security Conformance：RELEASE_BLOCKED。

## 4. 冻结计数与阻断

RATIFIED/FIELD_CLOSED/MACHINE_REGISTERED/CONFORMANCE_FROZEN 全 0；
P17 patch `applied=false`、WIRE_LOCATION_UNDECIDED 保持；
P12-P20 oracle 计数（9/43/53/55/44/36/68）零变化，新增 P21 = 70，不混计。
