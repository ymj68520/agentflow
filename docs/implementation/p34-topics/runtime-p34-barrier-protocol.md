# P34 主题 4：十五相位确定性屏障协议

`CrashPhase::all()` 固定 15 个屏障（模型校验 Rule 2 断言数量），覆盖 temp 写/文件 sync/generation rename/
目录 sync/指针写与 sync/指针 rename/根目录 sync/ACK 的 BEFORE/AFTER 边界；行协议令牌仅 `READY`、
`PHASE_REACHED`、`RESULT`、`RELEASE` 四个，畸形行 LCR-012、未知令牌 LCR-011、不可安装屏障 LCR-013、
角色非法 LCR-014。屏障由管道握手驱动，设计上无 sleep/无定时器轮询；`stage_to_barriers()` 把崩溃窗口
10 阶段映射到 9 对屏障名，子二进制与监督器共享同一令牌表。
