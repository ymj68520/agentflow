# P34 主题 6：协作式单写者守卫

`LocalSingleWriterGuard::acquire` 在沙箱根创建 `writer.lock`（`WriterLockRecord` 经校验构造器生成，
含 run/owner/store 身份、pid、epoch、角色），持久化由私有 `persist_lock` 完成；重入冲突 LCR-031，
异常退出残留锁 LCR-032，异 store 身份 LCR-034，接管缺少监督器确认退出证据 LCR-037（`supervised_takeover`
仅在 `SupervisorExitEvidence` 令牌匹配时放行）。`validate_commit` 在提交前复核锁与指针一致性（LCR-036）。
保证范围明确为**同机协作式**：`LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED`，不声称跨进程/内核级互斥，
同 uid 敌对进程威胁保持开放（probe 121/122/124/125 证明字段与构造器对 release crate 不可达）。
