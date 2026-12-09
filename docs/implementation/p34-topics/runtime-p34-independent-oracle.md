# P34 主题 10：独立 Python 预言机与 168 用语料

`tools/local-crash-recovery-oracle.py` 仅用标准库、可在 `python3 -I` 下复跑，从不读取 Rust 输出；
期望判定源自 INV-P34-01..07、确定性屏障与冻结事务契约。语料 168 例 = 96 RUNTIME + 72 STRUCTURAL +
27 真实 child_termination，分组 A16 B16 C24 D20 E18 F18 G16 H16 I12 J12，全部
`freeze_eligibility: BLOCKED`，MD5 钉住 `53415e40ab80235904a8058c25345688`（重生成字节一致）。
Rust 门禁逐例比对 verdict，篡改 provenance/count/marker/expected 的四个集成测试证明负例会被拒绝；
无实验开关时运行时用例诚实报告 NOT_RUN，不产生伪造通过。
