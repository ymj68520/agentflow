# p36-compatibility-readiness

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 就绪面（已机器验证）

| 面 | 证据 | 状态 |
|---|---|---|
| DTI 诊断族 | DTI-001..048 连续唯一，单测 `dti_codes_are_contiguous_and_unique` | 闭合 |
| 持久事务索引 | 确定性编解码、三决策、交叉验证，7 项索引单测 | 闭合 |
| V1 快照 | AFP36LS1 独立 magic，双摘要，roundtrip/外 store/尾字节拒绝 | 闭合 |
| 磁盘头 CAS | DH 12 案 + 跨进程 px 系列 + gate R-04..R-06/R-14/R-17 | 闭合（本地） |
| ACK/恢复 | AR 10 案 + gate R-10/R-11，禁止 NOT_APPLIED 推断 | 闭合（本地） |
| V0/V1 兼容 | V0 字节零改写、遗留裁定、无隐式迁移 | 闭合 |
| 独立 oracle | 184 案 0 失败（RUNTIME 132 / PROCESS 46 / EVIDENCE 6），15 篡改 PASS | 闭合 |
| 发布探针 | 156/156 独立验证、语义九字段、verify.sh PASS | 闭合（编译面） |
| Gate 28 | 模型 0 错误、29 嵌入式判定全过、8 投影字节相等、EXIT=0 | 闭合 |
| 工程质量 | fmt 零 diff、workspace clippy -D warnings 0、workspace 测试 0 失败、release 构建 0 警告 | 闭合 |
| 冻结面 | 14 digest / 22-11-13-5 opcode / ABI / Spec / Rules / Cargo.lock MD5 不变、无新外部依赖 | 闭合 |

## 未就绪面（持续 BLOCKED / UNVERIFIED）

1. **生产持久后端**：V1 仍是 TEST_ONLY/LOCAL_PROTOTYPE，无生产 ACK/witness/admission 类型。
2. **外部 exactly-once**：本地重放幂等不覆盖网络与 provider 副作用（DTI-044）。
3. **断电/宿主崩溃持久性**：受控 SIGKILL 是进程生命周期证据（DTI-046），无块层实验。
4. **同 UID 敌对进程**：advisory flock 不强制，T20 保持 STRUCTURAL blocker（DTI-047）。
5. **精确 rustc 1.89**：仍仅声明性 MSRV，实测工具链 1.92.0/1.96.1。
6. **V0 历史重放**：V0 无索引帧，相关事务历史在结构上不可证明，只能读不能升级。
7. **release readiness**：`RELEASE_BLOCKED` 常量化钉死，DTI-048 禁止在 blocker 存在时打开。

## 裁定适用范围

`P36_LOCAL_DURABLE_TRANSACTION_IDENTITY_VERIFIED` 仅覆盖：协作式 Linux 进程、
advisory flock、受控本地沙箱内的持久事务身份、重放幂等、冲突拒绝与磁盘头 CAS。
任何超出该作用域的声称都被 DTI-044..048 与 gate 28 治理字段拒绝。
