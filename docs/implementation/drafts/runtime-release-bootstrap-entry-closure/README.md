# runtime-release-bootstrap-entry-closure（P40 Gate 32 草案投影）

> INTERNAL DRAFT / EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
> NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN / freeze_eligibility=BLOCKED / ratified=false

本目录的八个 `*.draft.json` 只能通过下列命令重新生成，手写或改写都会让门 32
的字节比对失败；`release-bootstrap-entry-oracle.json` 由独立 Python oracle 生成：

```bash
# 八个投影（gate phase 3）
cargo run --locked --offline -j 1 -p af-spec --bin spec-check -- \
  release-bootstrap-entry-closure export <kind>

# 独立 216 案 oracle（同时重写本目录的 oracle 工件）
python3 -I tools/release-bootstrap-entry-oracle.py
```

其中投影 `<kind>` 为：

- `legacy-entry-inventory`
- `compatibility-contracts`
- `protected-observation-boundary`
- `classifier-authority`
- `error-fallback-closure`
- `release-surface-coverage`
- `historical-compatibility`
- `approval-readiness`
- `oracle-actual`（内嵌判决的机器导出；独立 216 案 Python oracle 工件另存于证据目录）

所有投影保持七键信封结构（`projection/status_markers/previous_draft/source_rule/
actual_test/evidence_type/evidence_level/residual_blocker/approval_status/detail`），
`approval_status` 恒为 `RELEASE_BLOCKED`，治理非声称（hostile same-UID、
production read linearization、power-loss durability）恒为 false/UNVERIFIED。

`release-bootstrap-entry-oracle.json` 顶层为 `{summary, cases}`，包含 216 个
互斥通道案例（RUNTIME / RUNTIME_PROCESS / STRUCTURAL / EVIDENCE）与
17 个 FAIL-CLOSED 篡改自校验记录。
