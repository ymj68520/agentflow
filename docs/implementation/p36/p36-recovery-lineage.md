# p36-recovery-lineage

> INTERNAL DRAFT / NOT_NORMATIVE / NOT_WIRE / NOT_GOLDEN_FROZEN

## 恢复词汇

`DurableRecoveryVerdict` 五态（`durable/tx_store.rs`）：

- `NotCommittedWithEvidence`：无指针且无候选；
- `PreparedOnly`：无指针但 tmp 候选存在（AR-01/02）；
- `CommittedV1`：V1 头解码且索引交叉验证通过，返回可用句柄与重建状态；
- `LegacyV0WithoutIndex`：V0 头可读但不能证明事务历史；
- `Corrupted(DTI)`：摘要/交叉验证/指针一致性失败，句柄被扣留。

## 恢复时的身份链交叉验证

打开 V1 沙箱时依次执行：

1. 指针 store 身份比对（异 store → DTI-022）；
2. magic/version/长度边界与双摘要重算；
3. 指针代际与快照头代际一致（DTI-019）；
4. `verify_against_payload`：record/permit 引用存在性、gen/rev 头界、
   disposition 合法性（DTI-013/014/016/038）；
5. `reconstruct_payload` 重建 `ProtectedAppendState`（复用 P33 恢复器）；
6. 句柄内存代际/修订/索引与磁盘头对齐。

## 接管不重置历史（DTI-030）

`dh16` 与 `integrity_history_is_cumulative_across_reopens` 证明：新句柄重开后
索引条目累积，代际单调；`px07` 的 SIGKILL 后新进程重放返回既有事实，
generation 不回退、不新增。

## 查询合同

`query_transaction` 仅两态：`Found(entry)` 与 `HistoryUnknown`。
UNKNOWN 是显式证据态而非 NOT_APPLIED 推断（TI-16、R-11、E14 进程证据）。
旧回执比对见 AR-12：回执身份与材料摘要必须与持久条目逐字相等。
