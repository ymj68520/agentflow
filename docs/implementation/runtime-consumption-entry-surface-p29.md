# P29 受保护入口面（runtime-consumption-entry-surface）

> INTERNAL DRAFT。P29 入口清单（`p29-capability-and-consumption-entry-inventory.md`）的执行侧追踪。

## 1. 入口变化

| 入口 | P28 状态 | P29 状态 |
|---|---|---|
| `AuditStream::append` | 公开，拒绝受保护类别（TBV-018） | 不变 |
| `AuditStream::append_protected` | 公开机械层 | **pub(crate)**，仅同 crate issuer/账本可达（probe #65 E0624） |
| `PermitConsumptionLedger::consume_and_append` | 不存在 | 唯一公开受保护写入口 |
| `RepairTransactionLedger::commit` | 直接机械追加 | 追加前纯消费验证，仍单 swap |
| `append_correction_authorized` | 4 参 | 新增 `&mut PermitConsumptionLedger` 第 5 参 |
| `AuditRecorder::pre_action_durable_permitted` | 直接机械追加 | 内置 `permit_ledger`，走完整消费路径 |
| `commit_authorization_record` | target 三参 | target+domain+transaction+revision 七参，revalidate + 幂等 |

## 2. 可达性结论（外部依赖方视角）

外部 crate 可构造 TEST_ONLY registry、发布自有 snapshot、取得 handle、铸造 TestOnlyHandle permit 并通过账本完成受保护追加；但：

1. 所有结果事实属于 TestOnly 域，`fact_domain(generation)` 可查询；
2. 无法构造 AuthorityIssued permit（issuer 为 pub(crate)）；
3. 无法绕过账本调用机械追加（E0624）；
4. 无法自声明域或构造所有者令牌（E0616）；
5. 生产提升被 PCV-001/006 恒定拒绝。

## 3. 测试与证据

- `release_runtime_surface`（3）：仅用公开 API 的端到端 harness、无发布时 TBV-003、六态恢复。
- release probe 72 个连续编译负例，verify.sh 要求错误码落在白名单且无 E0432 环境错误。
- 21 个 spec-check 门禁全 EXIT=0，通用投影/seed/other 记录路径无回归。

## 4. 剩余阻断

统一入口是模型约束而非 OS 隔离；同进程任意代码执行仍可访问内存状态；权限域标记不随 wire 传输。
