# P33 主题 5：Sync/ACK 边界

ACK 只在全部 write/sync/rename/目录 sync 完成后返回（INV-P33-02），六类 ACK stage 可区分。
`write()` 成功不等于 durable commit；提前 ACK 为 DLV-024。ACK 丢失保留已提交事实，恢复走查询而非重跑。
