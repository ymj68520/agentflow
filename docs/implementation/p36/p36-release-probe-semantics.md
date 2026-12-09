# p36-release-probe-semantics

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 156 探针的语义分层

P36 在 144 个 P35 探针后追加 #145..#156，全部为编译期私有面拒绝：

| # | 目标 | 预期错误性质 |
|---|---|---|
| 145 | `durable::tx_index::DurableTransactionIndex` 模块私有 | E0603 |
| 146 | 索引条目 `material_digest_hex` 私有字段改写 | E0451/E0616 |
| 147 | `TransactionDisposition` 枚举不可外部构造 | E0603 |
| 148 | `LocalDurableSnapshotV1` 类型私有 | E0603 |
| 149 | V1 存储 `disk_generation` 私有字段伪造 | E0451/E0616 |
| 150 | 私有 `read_pointer` 磁盘头读取函数 | E0603/E0624 |
| 151 | 私有 `corrupt_outcome` 构造器 | E0603 |
| 152 | V1 `encode` 私有关联函数 | E0624 |
| 153 | 私有 `build_index_entry` 条目构造 | E0624 |
| 154 | `tx_store` 私有模块路径不可达 | E0603 |
| 155 | 存储内索引私有字段清空/替换 | E0451/E0616 |
| 156 | 不存在的 `claim_external_exactly_once` 方法 | E0599 |

## 独立验证合同

- `verify-independent.py` 为每个探针生成独立 scratch crate，要求：独立编译失败、
  错误 span 落在探针自身行、零环境错误（E0432/E0433 等判失败）。
- 结果：156/156 `INDEPENDENTLY_VERIFIED`，failed=0，environment_failures=0；
  报告含 `legacy_probe_count=132 / p35_probe_count=12 / p36_probe_count=12`。
- `semantic-coverage.py` 产出九字段语义映射；
  `COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE` 推断继续被机器拒绝，
  RUNTIME_GUARD 状态必须绑定磁盘上真实存在的 `#[test]`。
- `verify.sh` 整 crate 负向构建 PASS，错误性质白名单不变。

## 非声称

探针证明的是发布依赖无法构造/触达私有事务面；它不证明运行时对抗能力，
也不打开 release readiness（gate 28 钉死 RELEASE_BLOCKED）。
