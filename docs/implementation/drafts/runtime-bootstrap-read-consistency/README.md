# runtime-bootstrap-read-consistency（P39 Gate 31 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false

本目录的八个 `*.draft.json` 与 `bootstrap-consistency-oracle.json`
只能通过下列命令重新生成，手写或改写都会让门 31 的字节比对失败：

```bash
cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- \
  bootstrap-read-consistency-closure export <kind>
```

其中 `<kind>` 为：

- `bootstrap-entry-surfaces`
- `current-head-observation`
- `bootstrap-lock-identity`
- `snapshot-read-lifetime`
- `readonly-admission`
- `bootstrap-writer-gc-races`
- `recovery-and-liveness`
- `approval-readiness`
- `oracle-actual`（内嵌 26 判决的机器导出，独立 208 案 Python oracle 的工件另存于证据目录）

所有投影保持 P33..P38 草案的七键信封结构，`approval_status`
恒为 `RELEASE_BLOCKED`，治理非声称（hostile same-UID、production
linearization、power-loss durability）恒为 false。
