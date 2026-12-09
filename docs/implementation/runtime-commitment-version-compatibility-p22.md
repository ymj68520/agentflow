# P22 承诺版本与兼容性

> **文档编号**：AF-COMMITMENT-COMPAT-P22@1
> **日期**：2026-11-06
> **机器投影**：`commitment-compatibility.draft.json`
> **纪律**：不静默覆盖历史；旧版本不得自动提升安全等级。

## 1. 三版本枚举

`CommitmentVersion`：

| 版本 | 前缀 | 新 action witness | 历史只读 |
|---|---|---|---|
| `LegacyTruncated`（P21） | `bound:` | 否（CPC-003） | 是 |
| `FullWidthV2`（P22） | `bound-v2:` | 是 | 是 |
| `Unknown` | 无匹配前缀 | 否 | 否 |

`classify_key()` 按结构前缀判定，不依赖调用方声明。

## 2. 兼容性影响（任务 §4.2）

- Existing/New Draft Digest：P18 record digest 帧算法不变，仅 key 内容从截断变完整；
- Idempotency Key：V2 长度显著增加（完整 64 hex）；
- Record Core：经 `bound_record_core` 自动使用 V2；
- Witness：bound witness 仅接受 V2 承诺材料；
- Admission：MandatoryActionGate 经 `verify_committed_binding` 隐式拒绝 legacy；
- Replay：不同承诺即不同 idempotency key，无静默碰撞；
- 历史 Projection：P18–P21 字节不动，P22 新增独立目录。

## 3. 无生产历史的证据边界

所有 draft 均为未发布内部类型，无生产消费者；但仍按“有历史”处理：
旧 key 保留读取能力、禁止新授权，避免把“无生产流量”误报为“升级零风险”。
