# P34 主题 13：release 边界与 INTERNAL_DRAFT 投影

`tools/release-probe` 编译负例从 120 增至 132：121..132 覆盖 run identity/child handle/epoch/guard/
lock record 的私有字段（E0616）与 persist_lock、admission::check、ensure_within、recovery 模块、
p34_matrix::RUN 的私有路径（E0603）；全 crate 无 `unsafe`/`zeroed`，`verify.sh` 断言只接受可见性/类型类
错误，E0432 类环境错误直接判失败。八份投影 JSON 保持 INTERNAL_DRAFT，带四个状态标记
`EXPERIMENTAL_BYTES` / `NOT_NORMATIVE_EXPECTED` / `NOT_WIRE_COMPATIBLE` / `NOT_GOLDEN_FROZEN`，
`ratified: false`、`ratified_decisions: 0`；门禁对投影做逐字节比对，字节漂移即失败。
