# P41-13 Compatibility and Release Readiness

> source → previous gap → implementation → actual test → evidence level → residual blocker

## Source
Gate 33 `runtime_store_genesis_admission`, the eight draft projections, the
224-case independent oracle and the 216-probe release surface.

## Previous gap
The new genesis surface had to be integrated without disturbing the frozen
P18–P40 contracts.

## Implementation
No historical JSON corpus, opcode, digest domain, ABI, rule count or journal
event changes. `Cargo.lock` md5 stays `bb48df4897a17ca3d2281e303f6250f0`
(the new `[[bin]]` adds no dependency). The gate enforces 56 GNV codes,
F56/T32 dimensions, the sealed-authority source markers, the MSRV 1.89
contract, eight byte-stable projections and the executed decisive machine
fields, all ending at `RELEASE_BLOCKED`.

## Actual test
`spec-check store-genesis-admission` (model + embedded oracle + 8/8 byte
comparison), `tools/store-genesis-admission-oracle.py` (224 cases, 18
tampers), `tools/release-probe/verify-independent.py` (216 probes).

## Evidence level
`STRUCTURAL_VERIFIED` plus executed runtime/process evidence per row.

## Residual blocker
Release stays blocked pending production authority, hostile-UID isolation
and power-loss durability; nothing in P41 opens those surfaces.
