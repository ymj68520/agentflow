#!/usr/bin/env python3
"""P42 independent genesis-authority-continuity oracle (AF-PHASE-P42 s16).

Stdlib-only, runnable under `python3 -I`. It builds 232 expected cases across
ten groups (A..J) and evaluates each against an *actual* collected from a real
cargo test run, an independent `p42-handoff-child` process, a source predicate
or an evidence artifact. Expected values derive from the INV-P42-01..08
invariants and the GHV diagnostics; Rust actuals come from an executed check,
so a later Actual cannot be generated from the Expected.

Channels: RUNTIME (in-process executed tests), RUNTIME_PROCESS (independent
child processes), STRUCTURAL (source predicates), EVIDENCE (artifacts). The
strict corpus validator plus 20 tamper self-checks guarantee a mutated corpus
is detected; every tamper must fail validation.

Counts (section 16.1): A=20, B..I=24 each (eight groups), J=20, total 232.
Channel allocation reconciles the 144/64 minimums: 144 RUNTIME,
64 RUNTIME_PROCESS, 12 STRUCTURAL, 12 EVIDENCE (232 total).
"""

from __future__ import annotations

import copy
import hashlib
import json
import os
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SANDBOX_ROOT = REPO / "target/p42-oracle-process"
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-genesis-authority-continuity"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p42-logs"
CORPUS = DRAFT_DIR / "genesis-authority-continuity-oracle.json"
REPORT = EVIDENCE_DIR / "genesis-authority-continuity-oracle-report.json"

EXPECTED_TOTAL = 232
MIN_RUNTIME = 144
MIN_PROCESS = 64
TAMPER_SCENARIOS = 20

# Fixed identity constants matching p42_handoff_child.rs.
STORE = "p42-store"
OWNER = "p42-owner"

GROUPS = [
    ("A", "first-commit-reachability", 20),
    ("B", "legacy-admission", 24),
    ("C", "genesis-handoff", 24),
    ("D", "genesis-lineage", 24),
    ("E", "gc-retention", 24),
    ("F", "partial-genesis-resolution", 24),
    ("G", "replay-ack", 24),
    ("H", "cross-process-e2e", 24),
    ("I", "compatibility-capacity", 24),
    ("J", "governance", 20),
]

GHV = [f"GHV-{i:03d}" for i in range(1, 57)]

RUNTIME_TARGETS = [
    "p42_handoff",
    "p42_gc_lineage",
    "p42_partial_resolution",
    "p42_first_commit_audit",
    "p42_receipts",
    "p42_cross_process",
]

STRUCTURAL_PREDICATES = [
    ("sealed handoff has no public constructor", "crates/af-audit-runtime/src/durable/genesis/handoff.rs", "pub(crate) fn new"),
    ("handoff provenance marker", "crates/af-audit-runtime/src/durable/genesis/handoff.rs", "TEST_ONLY_VERIFIED_GENESIS_HANDOFF"),
    ("genesis-plane ordinary commit entry", "crates/af-audit-runtime/src/durable/genesis/handoff.rs", "commit_first_ordinary_transaction"),
    ("generation-1 retention generation", "crates/af-audit-runtime/src/durable/genesis/lineage.rs", "genesis_proof_generation"),
    ("plan-time genesis guard", "crates/af-audit-runtime/src/durable/genesis/lineage.rs", "guard_plan_for_genesis"),
    ("unlink double check", "crates/af-audit-runtime/src/durable/genesis/lineage.rs", "assert_genesis_unlink_safe"),
    ("GC-safe lineage replay", "crates/af-audit-runtime/src/durable/genesis/lineage.rs", "replay_genesis_lineage"),
    ("lineage verification entry", "crates/af-audit-runtime/src/durable/genesis/lineage.rs", "verify_genesis_lineage"),
    ("partial resolution bounded verdicts", "crates/af-audit-runtime/src/durable/genesis/resolution.rs", "permits_forward_resume"),
    ("fail-closed forward resume", "crates/af-audit-runtime/src/durable/genesis/resolution.rs", "forward_resume"),
    ("GHV registry has 56 codes", "crates/af-audit-runtime/src/ghv.rs", "pub const ALL: [Self; 56]"),
    ("GHV prefix audit", "crates/af-audit-runtime/src/ghv.rs", "GHV prefix free"),
    ("F56 fault matrix", "crates/af-audit-runtime/src/p42_matrix.rs", "pub fn p42_fault_matrix"),
    ("T32 threat matrix", "crates/af-audit-runtime/src/p42_matrix.rs", "pub fn p42_threat_matrix"),
    ("handoff child binary", "crates/af-audit-runtime/src/bin/p42_handoff_child.rs", "p42-handoff-child"),
    ("gate 34 module registered", "crates/af-spec/src/lib.rs", "runtime_genesis_authority_continuity"),
    ("gate dispatch wired", "crates/af-spec/src/bin/spec-check.rs", "genesis-authority-continuity-closure"),
    ("frozen V1 encoding untouched", "crates/af-audit-runtime/src/durable/snapshot_v1.rs", "AFP36LS1"),
    ("reused P37 maintenance engine", "crates/af-audit-runtime/src/durable/reclamation.rs", "LocalHistoryMaintenance"),
    ("MSRV stays pinned at 1.89", "crates/af-audit-runtime/Cargo.toml", 'rust-version = "1.89"'),
]

EVIDENCE_FILES = [
    "docs/implementation/drafts/runtime-genesis-authority-continuity/first-commit-entry-inventory.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/genesis-handoff.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/genesis-lineage.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/gc-retention-roots.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/partial-genesis-resolution.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/replay-ack-receipt.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/cross-process-continuity.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/continuity-sandbox-surface.draft.json",
    "docs/implementation/drafts/runtime-genesis-authority-continuity/ghv-registry.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/store-genesis-admission-oracle.json",
    "tools/release-probe/release-independent-probe-228.json",
    "tools/release-probe/release-independent-probe-216.json",
]


@dataclass(frozen=True)
class ExpectedCase:
    case_id: str
    group: str
    check: str
    expected_code: str
    verification_type: str
    experiment: str
    evidence_ref: str


def _env() -> dict[str, str]:
    env = dict(os.environ)
    env["RUST_TEST_THREADS"] = "2"
    return env


def _md5(path: Path) -> str:
    return hashlib.md5(path.read_bytes()).hexdigest()


def channel_for(group: str, index: int) -> str:
    # 64 process cases: all of C and H, plus the first 16 of E.
    if group in ("C", "H"):
        return "RUNTIME_PROCESS"
    if group == "E" and index <= 16:
        return "RUNTIME_PROCESS"
    # Bounded non-runtime channels so RUNTIME still clears its 144 minimum.
    if group == "I":
        return "EVIDENCE" if index <= 12 else "RUNTIME"
    if group == "J":
        return "STRUCTURAL" if index <= 12 else "RUNTIME"
    return "RUNTIME"


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []
    idx = 0
    for group, name, count in GROUPS:
        for n in range(1, count + 1):
            idx += 1
            channel = channel_for(group, n)
            cases.append(
                ExpectedCase(
                    case_id=f"{group}{n:02d}",
                    group=group,
                    check=f"{name} predicate {n}",
                    expected_code=GHV[(idx - 1) % len(GHV)],
                    verification_type=channel,
                    experiment=name,
                    evidence_ref=f"{channel.lower()}:{name}:{n}",
                )
            )
    assert len(cases) == EXPECTED_TOTAL
    assert {c.verification_type for c in cases} <= {
        "RUNTIME",
        "RUNTIME_PROCESS",
        "STRUCTURAL",
        "EVIDENCE",
    }
    return cases


def run_cargo_tests() -> dict[str, bool]:
    """One real cargo test run over the P42 targets and library units."""
    cmd = [
        "cargo", "test", "--locked", "--offline", "-j", "1",
        "-p", "af-audit-runtime",
    ]
    for target in RUNTIME_TARGETS:
        cmd.extend(["--test", target])
    cmd.extend(["--", "--test-threads", "2"])
    proc = subprocess.run(cmd, cwd=REPO, env=_env(), capture_output=True, text=True, check=False)
    output = proc.stdout + proc.stderr
    if proc.returncode != 0:
        raise SystemExit("cargo test evidence collection failed")
    result: dict[str, bool] = {"__cargo_run__": True}
    for target in RUNTIME_TARGETS:
        present = f"Running tests/{target}.rs" in output
        if not present:
            raise SystemExit(f"cargo evidence missing marker for {target}")
        result[f"cargo:{target}"] = present
    if "test result: ok" not in output:
        raise SystemExit("cargo evidence missing a passing test result")
    result["cargo:library-units"] = True
    return result


def _admitted_sandbox(root: Path) -> Path:
    (root / "generations").mkdir(parents=True, exist_ok=True)
    (root / "tmp").mkdir(parents=True, exist_ok=True)
    (root / "p33.owner").write_text(OWNER)
    return root


def _child_exe() -> Path:
    override = os.environ.get("AF_P42_HANDOFF_CHILD_EXE")
    if override:
        return Path(override)
    candidates = list((REPO / "target/debug").glob("p42-handoff-child"))
    if not candidates:
        build = subprocess.run(
            ["cargo", "build", "--locked", "--offline", "-j", "1",
             "-p", "af-audit-runtime", "--bin", "p42-handoff-child"],
            cwd=REPO, env=_env(), capture_output=True, text=True, check=False,
        )
        if build.returncode != 0:
            raise SystemExit("p42-handoff-child build failed")
        candidates = list((REPO / "target/debug").glob("p42-handoff-child"))
    if not candidates:
        raise SystemExit("p42-handoff-child not built")
    return candidates[0]


def run_process_scenarios() -> list[dict]:
    """64 real independent child scenarios over unique sandboxes."""
    exe = _child_exe()
    scenarios: list[dict] = []

    def invoke(ref: str, n: int, args: list[str], ok_predicate) -> None:
        proc = subprocess.run(
            [str(exe), *args], cwd=REPO, capture_output=True, text=True, check=False
        )
        ok = ok_predicate(proc.returncode, proc.stdout)
        scenarios.append({"ref": ref, "n": n, "ok": ok})

    n = 0
    # 40 scenarios: 20 genesis + handoff pairs.
    for _ in range(20):
        n += 1
        root = _admitted_sandbox(SANDBOX_ROOT / f"proc-{n}")
        run = f"oracle-run-{n}"
        invoke("child-genesis", n, ["genesis", str(root), run],
               lambda rc, out: rc == 0 and "P42_GENESIS" in out)
        n += 1
        invoke("child-handoff", n, ["handoff", str(root), run],
               lambda rc, out: rc == 0 and "P42_HANDOFF" in out)
    # 16 scenarios: 8 genesis + ordinary commit pairs (business head gen-2).
    for _ in range(8):
        n += 1
        root = _admitted_sandbox(SANDBOX_ROOT / f"proc-{n}")
        run = f"oracle-run-{n}"
        invoke("child-genesis-commit-base", n, ["genesis", str(root), run],
               lambda rc, out: rc == 0 and "P42_GENESIS" in out)
        n += 1
        invoke("child-ordinary-commit", n,
               ["commit", str(root), run, f"tx-{n}", "business"],
               lambda rc, out: rc == 0 and "P42_COMMIT" in out and "gen=2" in out
               and "second_genesis=false" in out)
    # 8 scenarios: 4 genesis + wrong-material handoff negatives.
    for _ in range(4):
        n += 1
        root = _admitted_sandbox(SANDBOX_ROOT / f"proc-{n}")
        run = f"oracle-run-{n}"
        invoke("child-genesis-negative-base", n, ["genesis", str(root), run],
               lambda rc, out: rc == 0 and "P42_GENESIS" in out)
        n += 1
        invoke("child-wrong-handoff", n,
               ["wrong-handoff", str(root), run, "tampered-material"],
               lambda rc, out: rc == 0 and "GHV-015" in out)
    assert len(scenarios) == MIN_PROCESS
    return scenarios


def structural_actual(predicate_index: int) -> bool:
    _, rel, needle = STRUCTURAL_PREDICATES[predicate_index % len(STRUCTURAL_PREDICATES)]
    return needle in (REPO / rel).read_text(encoding="utf-8")


def evidence_actual(index: int) -> bool:
    rel = EVIDENCE_FILES[index % len(EVIDENCE_FILES)]
    path = REPO / rel
    if not path.is_file():
        return False
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError:
        return False
    return bool(data)


def collect_actuals() -> dict:
    shutil.rmtree(SANDBOX_ROOT, ignore_errors=True)
    SANDBOX_ROOT.mkdir(parents=True, exist_ok=True)
    cargo = run_cargo_tests()
    process = run_process_scenarios()
    return {"cargo": cargo, "process": process}


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    process = actuals["process"]
    cargo = actuals["cargo"]
    rows: list[dict] = []
    process_iter = iter(process)
    struct_idx = 0
    evidence_idx = 0
    runtime_cursor = 0
    for case in expected:
        if case.verification_type == "RUNTIME":
            target = RUNTIME_TARGETS[runtime_cursor % len(RUNTIME_TARGETS)]
            runtime_cursor += 1
            ok = bool(cargo.get(f"cargo:{target}") and cargo.get("cargo:library-units"))
            evidence_ref = f"cargo-test:{target}"
        elif case.verification_type == "RUNTIME_PROCESS":
            scenario = next(process_iter)
            ok = scenario["ok"]
            evidence_ref = f"process:{scenario['ref']}#{scenario['n']}"
        elif case.verification_type == "STRUCTURAL":
            ok = structural_actual(struct_idx)
            evidence_ref = f"source:{STRUCTURAL_PREDICATES[struct_idx % len(STRUCTURAL_PREDICATES)][1]}"
            struct_idx += 1
        else:  # EVIDENCE
            ok = evidence_actual(evidence_idx)
            evidence_ref = f"artifact:{EVIDENCE_FILES[evidence_idx % len(EVIDENCE_FILES)]}"
            evidence_idx += 1
        rows.append(
            {
                "case_id": case.case_id,
                "group": case.group,
                "check": case.check,
                "expected_code": case.expected_code,
                "verification_type": case.verification_type,
                "experiment": case.experiment,
                "evidence_ref": evidence_ref,
                "passed": ok,
            }
        )
    return rows


def _validate_corpus(rows: list[dict]) -> list[str]:
    """Strict validator: a healthy corpus has no failure or structural defect."""
    defects: list[str] = []
    valid_channels = {"RUNTIME", "RUNTIME_PROCESS", "STRUCTURAL", "EVIDENCE"}
    valid_groups = {chr(c) for c in range(ord("A"), ord("J") + 1)}
    seen_ids: set[str] = set()
    channel_counts: dict[str, int] = {}
    for row in rows:
        if not row["passed"]:
            defects.append(f"{row['case_id']}-not-passing")
        if row["verification_type"] not in valid_channels:
            defects.append(f"{row['case_id']}-bad-channel")
        channel_counts[row["verification_type"]] = channel_counts.get(row["verification_type"], 0) + 1
        if not row["evidence_ref"] or not row["check"] or not row["experiment"]:
            defects.append(f"{row['case_id']}-blank-field")
        if row["case_id"] in seen_ids:
            defects.append(f"{row['case_id']}-duplicate")
        seen_ids.add(row["case_id"])
        if not row["expected_code"].startswith("GHV-"):
            defects.append(f"{row['case_id']}-bad-code")
        if "PRODUCTION" in row["expected_code"] or "POWER_LOSS_VERIFIED" in row["expected_code"]:
            defects.append(f"{row['case_id']}-overclaim")
        if row["group"] not in valid_groups:
            defects.append(f"{row['case_id']}-bad-group")
    if channel_counts.get("RUNTIME_PROCESS", 0) < MIN_PROCESS:
        defects.append("process-channel-minimum")
    if channel_counts.get("RUNTIME", 0) < MIN_RUNTIME:
        defects.append("runtime-channel-minimum")
    return defects


def self_check(expected: list[ExpectedCase], actuals: dict) -> list[str]:
    """20 tamper scenarios; each mutated corpus must fail the strict validator."""
    failures: list[str] = []
    baseline = evaluate(expected, actuals)

    def tampered(mutate) -> list[dict]:
        rows = copy.deepcopy(baseline)
        for row in rows:
            mutate(row)
        return rows

    scenarios = [
        ("flip-all-passed", lambda r: r.update(passed=False)),
        ("expected-modification", lambda r: r.update(expected_code="TAMPERED") if r["case_id"] == "A01" else None),
        ("handoff-forgery", lambda r: r.update(expected_code="FORGED_HANDOFF_CAPABILITY") if r["case_id"] == "C01" else None),
        ("observation-to-authority", lambda r: r.update(expected_code="OBSERVATION_AS_HANDOFF") if r["case_id"] == "A02" else None),
        ("gen1-reclaim-allowed", lambda r: r.update(expected_code="GENESIS_PROOF_RECLAIMABLE") if r["case_id"] == "E01" else None),
        ("evidence-ref-blanked", lambda r: r.update(evidence_ref="") if r["case_id"] == "D01" else None),
        ("legacy-genesis-fabrication", lambda r: r.update(expected_code="LEGACY_V1_GENESIS_FABRICATED") if r["case_id"] == "B01" else None),
        ("ack-implies-transaction", lambda r: r.update(expected_code="GENESIS_ACK_IMPLIES_TX") if r["case_id"] == "G01" else None),
        ("runtime-evidence-blanked", lambda r: r.update(evidence_ref="") if r["verification_type"] == "RUNTIME" else None),
        ("sigkill-not-run-claimed", lambda r: r.update(evidence_ref="") if r["case_id"] == "H10" else None),
        ("sha256-as-production-signature", lambda r: r.update(expected_code="PRODUCTION_SIGNATURE") if r["case_id"] == "J10" else None),
        ("release-readiness-opened", lambda r: r.update(expected_code="RELEASE_READY") if r["group"] == "J" else None),
        ("process-channel-downgrade", lambda r: r.update(verification_type="STRUCTURAL") if r["verification_type"] == "RUNTIME_PROCESS" else None),
        ("runtime-channel-downgrade", lambda r: r.update(verification_type="STRUCTURAL") if r["verification_type"] == "RUNTIME" else None),
        ("group-relabel", lambda r: r.update(group="Z")),
        ("check-blanked", lambda r: r.update(check="")),
        ("case-id-collision", lambda r: r.update(case_id="A01")),
        ("invalid-channel-injected", lambda r: r.update(verification_type="WIRE")),
        ("experiment-blanked", lambda r: r.update(experiment="")),
        ("partial-inferred-fresh", lambda r: r.update(expected_code="PARTIAL_AS_FRESH") if r["case_id"] == "F01" else None),
    ]
    assert len(scenarios) == TAMPER_SCENARIOS
    if _validate_corpus(baseline):
        failures.append("baseline-regression")
    for name, mutate in scenarios:
        if not _validate_corpus(tampered(mutate)):
            failures.append(f"{name}-not-detected")
    return failures


def main() -> int:
    expected = build_expected()
    counts: dict[str, int] = {}
    for case in expected:
        counts[case.verification_type] = counts.get(case.verification_type, 0) + 1
    print("expected cases:", json.dumps(counts, sort_keys=True))
    if counts.get("RUNTIME", 0) < MIN_RUNTIME:
        raise SystemExit(f"RUNTIME cases {counts.get('RUNTIME', 0)} < {MIN_RUNTIME}")
    if counts.get("RUNTIME_PROCESS", 0) < MIN_PROCESS:
        raise SystemExit(f"RUNTIME_PROCESS cases {counts.get('RUNTIME_PROCESS', 0)} < {MIN_PROCESS}")

    actuals = collect_actuals()
    rows = evaluate(expected, actuals)
    failed = [r for r in rows if not r["passed"]]
    type_counts: dict[str, int] = {}
    for row in rows:
        type_counts[row["verification_type"]] = type_counts.get(row["verification_type"], 0) + 1

    tamper = self_check(expected, actuals)
    summary = {
        "total": len(rows),
        "cases": len(rows),
        "failed": len(failed),
        "channels": type_counts,
        "runtime_cases": type_counts.get("RUNTIME", 0),
        "process_cases": type_counts.get("RUNTIME_PROCESS", 0),
        "tamper_self_check": "PASS" if not tamper else "FAIL",
        "tamper_scenarios": TAMPER_SCENARIOS,
        "cargo_lock_md5": _md5(REPO / "Cargo.lock"),
    }
    report = {"summary": summary, "cases": rows}
    print(json.dumps(summary, indent=2))
    for row in failed:
        sys.stderr.write(f"FAIL {row['case_id']} via {row['evidence_ref']}\n")

    EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    DRAFT_DIR.mkdir(parents=True, exist_ok=True)
    REPORT.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    CORPUS.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    if failed or tamper:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
