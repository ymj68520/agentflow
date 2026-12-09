# P27 提交点权威边界（AS-01..AS-12 / TBV-008..012）

> INTERNAL DRAFT。源码：`freshness.rs`、`transaction.rs`、`authority_source.rs`。

## 1. 边界模型

受保护提交只允许以下序列，任何一步失败都在状态突变之前返回：

1. `verify_source(source, handle, expectation)`：解析当前 snapshot、校验 store 绑定、证明 binding 来源与修订；
2. `check(registry, store, expectation, fence, trusted_snapshot)`：P26 的 store/fence/CAS 与 grant 实时状态检查；
3. 单一 `self.working = candidate` 原子发布。

## 2. AS 反例到诊断的映射

| 反例 | 场景 | 诊断 |
|---|---|---|
| AS-01/02 | 自造 snapshot 与 binding 字段自匹配 | TBV-001/002 |
| AS-03 | 未发布即请求 handle | TBV-003 |
| AS-04 | 调用方自写修订号 | TBV-004（`AuthoritySourceRevision` 元组私有） |
| AS-05 | 重新发布后沿用旧 handle | TBV-005 |
| AS-06 | A registry 的 handle 交给 B | TBV-006 |
| AS-07 | 构造生产权威根 | TBV-007 |
| AS-08 | prepare 后来源修订推进 | TBV-008 |
| AS-09 | 来源身份被替换 | TBV-009 |
| AS-10/11 | store/fence 与 handle 绑定不符 | TBV-010 |
| AS-12 | 仅有格式正确的 proof 而无来源 | TBV-011 |
| 缺机器合同 | 以测试常量替代规范来源 | TBV-012 |

## 3. 与 P26 的关系

ECV 检查与 AF 故障注入全部保留：TBV 是前置的**来源**门，ECV 是后续的**新鲜性/对象**门。`AuthorityFreshnessFault` 的 FTV/ECV 双映射未改动，P25/P26 语料字节零变化。

## 4. 证据与阻断

`da_transaction.rs` 12 项在可信来源下端到端通过；`trusted_authority.rs` 覆盖全部负例。阻断：跨进程线性化、生产 Policy Authority Store。
