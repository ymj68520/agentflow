# p36-snapshot-index-integrity

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 同一原子块内的状态与索引

V1 帧布局（`durable/snapshot_v1.rs`）：

```text
AFP36LS1 | u32 version=1 | V0 同序头部 | payload 摘要 | payload 帧
         | index 摘要 | index 帧
```

索引不是独立文件：它与受保护状态共享一次 temp/sync/rename/dir-sync 序列，
因此不存在“状态已发布、索引未发布”的中间可观察态（§4.3）。
索引摘要标签 `p36.transaction-index`，恢复时重算比对，失败即 DTI-033。

## 交叉验证（verify_against_payload）

每个索引条目在恢复时校验：

- record 身份必须存在于 payload 流（否则 DTI-013）；
- permit 身份必须存在于 consumed 映射（否则 DTI-014）；
- commit_generation/revision 不得超过快照头（否则 DTI-038）；
- disposition 只允许 COMMITTED（否则 DTI-016）。

## 损坏注入观察

| 场景 | 手段 | 恢复裁定 |
|---|---|---|
| 截断索引帧 | 截断尾 2 字节 | Corrupted，不返回 handle |
| 字节翻转 | 末字节 XOR 0x01 | DTI-033 Corrupted |
| 头部快照缺失 | 删除 gen-N.snap | DTI-021 |
| 指针回滚 | 重写 commit.pointer | 下一次提交 DTI-017 |
| 孤儿代际 | 复制 gen-2 无指针 | 指针仍是权威，孤儿保留 |

所有损坏都不触发空索引重建（DTI-043）；SHA-256 仅内容完整性，
不构成来源认证。
