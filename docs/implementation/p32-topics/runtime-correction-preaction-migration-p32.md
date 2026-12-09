# P32 主题 4：Correction / Pre-action 迁移

correction 与 pre-action 均改在聚合上提交，P28/P29 的 operation/stream/seq/evidence/revision/
append-identity 完整绑定校验顺序与 PCV 诊断保持不变。recorder 的 AUDIT_RECORD_COMMITTED 与其
durable_witness/action_count 是不同事实平面，不互相推断（INV-P32 主题 4.5）。
