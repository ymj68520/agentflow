# Trusted Head 保证等级与独立参考（P19）

> **文档编号**：AF-TRUSTED-HEAD-P19@1
> **日期**：2026-11-06
> **机器投影**：`trusted-head.draft.json`
> **真实测试**：`af-audit-runtime/tests/trusted_head.rs`（6 测试）；oracle HEAD-01..05
> **纪律**：普通 label 不能升级信任；`EXTERNALLY_ANCHORED_HEAD_VERIFIED` 在 P19 不可达。

## 1. 五级保证（任务 §8.1）

| 级别 | Token | 证明内容 |
|---|---|---|
| 1 | CHAIN_SELF_CONSISTENT | 仅链自身链接/digest 一致 |
| 2 | TEST_REFERENCE_PINNED | 独立于待验证链的参考对象存在 |
| 3 | TEST_REFERENCE_MATCHED | 当前 head 与独立参考匹配 |
| 4 | AUTHENTICATED_HEAD_VERIFIED | 真实信任根认证（不可达，构造器恒 AHV-013） |
| 5 | EXTERNALLY_ANCHORED_HEAD_VERIFIED | 真实外部承诺（不可达，构造器恒 AHV-013） |

`evaluate_unpinned` 只允许级别 1；任何更高声称在无参考时返回 AHV-013。

## 2. TrustedHeadReference 取代字符串 label（任务 §8.2）

P18 的 `with_test_anchor("lab")` 已删除。新对象五字段：

- `stream`（绑定的 AuditStreamKey）；
- `expected_head_digest`（独立预期 digest，非链自身输出）；
- `expected_seq`（独立预期序列，seq=0 拒绝，AHV-012）；
- `provenance`（固定 `TEST_ONLY_TRUSTED_REFERENCE`）；
- `reference_version`（固定参考版本）。

`verify_stream` 先跑链自检，再依次校验 stream 身份、非空、seq、digest；任一不符 AHV-012，
全部匹配才返回 TEST_REFERENCE_MATCHED。Segment seal 改用 `with_test_reference(&reference)`，
不再存在自声明锚点路径。

## 3. 篡改实验覆盖（任务 §8.3，测试逐条对应）

合法链自检；中间记录修改；中间删除；末尾截断（参考仍指向旧 head → AHV-012）；
genesis 修改；整链重写并自洽（链自检通过但无法通过独立参考，F10）；expected head 被同时替换的情形属于
参考存储自身被攻破——超出内部 hash chain 能力（见信任边界）；anchor 缺失（AHV-012）；
错误 stream/seq/digest（AHV-012）；provenance 伪造（构造路径固定 marker，无法注入）；
segment seal 与 head 不一致（参考验证失败）。

## 4. 攻击模型与边界（任务 §8.4/§8.5）

| 攻击者能力 | 内部链+独立本地参考能否检测 |
|---|---|
| 偶发存储损坏 | 能（digest/链接失败） |
| 可改链但无权改可信参考 | 能（head 比对） |
| 同时改链与本地参考 | **不能**（无独立外部承诺） |
| 进程内任意代码执行 | 超出软件哈希机制 |

常量 `TRUST_BOUNDARY = "UNVERIFIED_WITHOUT_INDEPENDENT_TRUSTED_REFERENCE"` 进入投影；
不生成数字签名、不接 KMS/HSM/External Anchor/WORM；`CRYPTOGRAPHIC_ANCHOR_VERIFIED` 属禁止声称。
