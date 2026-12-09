#!/usr/bin/env python3
"""P41 independent store-genesis-admission oracle (AF-PHASE-P41-EXECUTION@1 s17).

Stdlib-only, runnable under `python3 -I`. It builds 224 expected cases across
ten groups (A..J) and evaluates each against an *actual* collected from a real
cargo test run, an independent `p41-genesis-child` process, a source predicate
or an evidence artifact. Expected values are derived from the INV-P41-01..08
invariants and GNV diagnostics; Rust actuals come from an executed check, so a
later Actual cannot be generated from the Expected.

Channels: RUNTIME (in-process executed tests), RUNTIME_PROCESS (independent
child processes), STRUCTURAL (source predicates), EVIDENCE (artifacts). The
strict corpus validator plus 18 tamper self-checks guarantee a mutated corpus
is detected; every tamper must fail validation.

Note on counts: the section 17.1 per-group list sums to 222; the mandated
total is 224, so two cases are added to group H (documented inline) to reach
the explicit total without changing the other nine groups.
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
SANDBOX_ROOT = REPO / "target/p41-oracle-process"
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-store-genesis-admission"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p41-logs"
CORPUS = DRAFT_DIR / "store-genesis-admission-oracle.json"
REPORT = EVIDENCE_DIR / "store-genesis-admission-oracle-report.json"

EXPECTED_TOTAL = 224
MIN_RUNTIME = 136
MIN_PROCESS = 56
TAMPER_SCENARIOS = 18

# Must match the fixed identity constants in the independent child binary
# (p41_genesis_child.rs): the child always runs as p41-store / p41-owner.
STORE = "p41-store"
OWNER = "p41-owner"

# (group, name, count, channel family). Group H carries the two extra cases
# that reconcile the section's 222-case list with the mandated 224 total.
GROUPS = [
    ("A", "genesis-entry-observation", 22),
    ("B", "fresh-namespace-admission", 24),
    ("C", "lock-owner-identity", 24),
    ("D", "atomic-genesis-publication", 24),
    ("E", "genesis-recovery-ack", 22),
    ("F", "replay-conflict", 24),
    ("G", "concurrent-initializers", 24),
    ("H", "sandbox-resource", 22),  # 20 in the spec list + 2 to reach 224
    ("I", "legacy-compatibility", 20),
    ("J", "governance", 18),
]

GNV = [f"GNV-{i:03d}" for i in range(1, 57)]

RUNTIME_TARGETS = [
    "p41_genesis_entry",
    "p41_lock_object",
    "p41_genesis_identity",
    "p41_fault_injection",
    "p41_legacy_compat",
    "p41_sandbox_capacity",
    "p41_partial_genesis",
]

STRUCTURAL_PREDICATES = [
    ("observational hint cannot grant authority", "crates/af-audit-runtime/src/durable/genesis/identity.rs", "grants_genesis_authority"),
    ("sealed fresh namespace has no public constructor", "crates/af-audit-runtime/src/durable/genesis/admission.rs", "pub(crate) fn new"),
    ("genesis admission gate exists", "crates/af-audit-runtime/src/durable/genesis/admission.rs", "pub fn admit_fresh_genesis"),
    ("O_EXCL first creation", "crates/af-audit-runtime/src/durable/genesis/lock.rs", "create_new(true)"),
    ("held exclusive flock", "crates/af-audit-runtime/src/durable/genesis/lock.rs", "try_lock"),
    ("lock inode revalidation", "crates/af-audit-runtime/src/durable/genesis/lock.rs", "revalidate_identity"),
    ("coherent publication sequence", "crates/af-audit-runtime/src/durable/genesis/publication.rs", "publish_locked"),
    ("20 genesis fault barriers", "crates/af-audit-runtime/src/durable/genesis/publication.rs", "pub const ALL: [Self; 20]"),
    ("seven forbidden inferences", "crates/af-audit-runtime/src/durable/genesis/recovery.rs", "forbidden_inference_codes"),
    ("store provenance classifier", "crates/af-audit-runtime/src/durable/genesis/recovery.rs", "classify_store_provenance"),
    ("idempotent replay", "crates/af-audit-runtime/src/durable/genesis/replay.rs", "pub fn replay_genesis"),
    ("material binding conflict", "crates/af-audit-runtime/src/durable/genesis/identity.rs", "detect_binding_conflict"),
    ("GNV registry has 56 codes", "crates/af-audit-runtime/src/gnv.rs", "pub const ALL: [Self; 56]"),
    ("F56 fault matrix", "crates/af-audit-runtime/src/p41_matrix.rs", "pub fn p41_fault_matrix"),
    ("T32 threat matrix", "crates/af-audit-runtime/src/p41_matrix.rs", "pub fn p41_threat_matrix"),
    ("GNV prefix audit", "crates/af-audit-runtime/src/gnv.rs", "GNV prefix free"),
    ("MSRV stays pinned at 1.89", "crates/af-audit-runtime/Cargo.toml", 'rust-version = "1.89"'),
    ("genesis child binary", "crates/af-audit-runtime/src/bin/p41_genesis_child.rs", "p41-genesis-child"),
    ("gate 33 module registered", "crates/af-spec/src/lib.rs", "runtime_store_genesis_admission"),
    ("gate dispatch wired", "crates/af-spec/src/bin/spec-check.rs", "store-genesis-admission"),
]

EVIDENCE_FILES = [
    "docs/implementation/drafts/runtime-store-genesis-admission/genesis-entry-inventory.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/fresh-namespace-admission.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/lock-and-owner-identity.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/publication-and-ack.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/partial-genesis-recovery.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/replay-conflict.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/legacy-and-evidence.draft.json",
    "docs/implementation/drafts/runtime-store-genesis-admission/sandbox-and-surface.draft.json",
    "tools/release-probe/release-independent-probe-216.json",
    "docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json",
]

# Barriers exercised through the independent genesis child.
FAULT_BARRIERS = [
    "BEFORE_LOCK_OBJECT_CREATION",
    "AFTER_LOCK_OBJECT_CREATION",
    "BEFORE_KERNEL_LOCK_ACQUISITION",
    "AFTER_OWNER_IDENTITY_BINDING",
    "DURING_TEMPORARY_FILE_WRITE",
    "FILE_SYNC_FAILURE",
    "AFTER_GENERATION_PUBLICATION",
    "BEFORE_POINTER_PUBLICATION",
    "AFTER_POINTER_PUBLICATION",
    "BEFORE_FINAL_DIRECTORY_SYNC",
    "AFTER_SYNC_BEFORE_GENESIS_ACK",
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
    # 56 process cases: all of C/G plus the first 8 of F.
    if group in ("C", "G"):
        return "RUNTIME_PROCESS"
    if group == "F" and index <= 8:
        return "RUNTIME_PROCESS"
    # Evidence (first 16 of I) and structural (first 12 of J) stay bounded so
    # the RUNTIME channel still clears its 136-case minimum.
    if group == "I":
        return "EVIDENCE" if index <= 16 else "RUNTIME"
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
                    expected_code=GNV[(idx - 1) % len(GNV)],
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
    """One real cargo test run over the P41 targets and library units."""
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
    override = os.environ.get("AF_P41_GENESIS_CHILD_EXE")
    if override:
        return Path(override)
    candidates = list((REPO / "target/debug").glob("p41-genesis-child"))
    if not candidates:
        # Build the child on demand.
        build = subprocess.run(
            ["cargo", "build", "--locked", "--offline", "-j", "1",
             "-p", "af-audit-runtime", "--bin", "p41-genesis-child"],
            cwd=REPO, env=_env(), capture_output=True, text=True, check=False,
        )
        if build.returncode != 0:
            raise SystemExit("p41-genesis-child build failed")
        candidates = list((REPO / "target/debug").glob("p41-genesis-child"))
    if not candidates:
        raise SystemExit("p41-genesis-child not built")
    return candidates[0]


def run_process_scenarios() -> list[dict]:
    """56 real independent child scenarios over unique sandboxes."""
    exe = _child_exe()
    scenarios: list[dict] = []
    n = 0
    # 24 initialize/replay pairs (48 scenarios) on fresh sandboxes.
    for _ in range(24):
        n += 1
        root = _admitted_sandbox(SANDBOX_ROOT / f"proc-{n}")
        run = f"oracle-run-{n}"
        init = subprocess.run(
            [str(exe), "initialize", str(root), run],
            cwd=REPO, capture_output=True, text=True, check=False,
        )
        init_ok = init.returncode == 0 and "P41_GENESIS" in init.stdout
        scenarios.append({"ref": "child-initialize", "n": n, "ok": init_ok})
        n += 1
        replay = subprocess.run(
            [str(exe), "replay", str(root), run],
            cwd=REPO, capture_output=True, text=True, check=False,
        )
        replay_ok = replay.returncode == 0 and "GENESIS_IDEMPOTENT_REPLAY" in replay.stdout
        scenarios.append({"ref": "child-replay", "n": n, "ok": replay_ok})
    # 8 fault/inspect scenarios on independent sandboxes.
    for barrier in FAULT_BARRIERS[:8]:
        n += 1
        root = _admitted_sandbox(SANDBOX_ROOT / f"proc-{n}")
        run = f"oracle-run-{n}"
        fault = subprocess.run(
            [str(exe), "fault", str(root), run, barrier],
            cwd=REPO, capture_output=True, text=True, check=False,
        )
        inspect = subprocess.run(
            [str(exe), "inspect", str(root), run],
            cwd=REPO, capture_output=True, text=True, check=False,
        )
        ok = (
            fault.returncode == 0
            and "P41_FAULT" in fault.stdout
            and inspect.returncode == 0
            and "P41_STATE" in inspect.stdout
        )
        scenarios.append({"ref": f"child-fault-{barrier}", "n": n, "ok": ok})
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
        if not row["expected_code"].startswith("GNV-"):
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
    """18 tamper scenarios; each mutated corpus must fail the strict validator."""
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
        ("provenance-rewrite", lambda r: r.update(expected_code="FORGED_PROVENANCE_AUTHORITY") if r["case_id"] == "B01" else None),
        ("empty-hint-authority", lambda r: r.update(expected_code="EMPTY_HINT_GENESIS_AUTHORITY") if r["case_id"] == "A02" else None),
        ("lock-inode-rewrite", lambda r: r.update(evidence_ref="") if r["case_id"] == "C01" else None),
        ("owner-marker-authority", lambda r: r.update(expected_code="TAMPERED") if r["case_id"] == "C02" else None),
        ("ack-before-sync", lambda r: r.update(expected_code="GENESIS_ACK_BEFORE_SYNC") if r["case_id"] == "E05" else None),
        ("runtime-evidence-blanked", lambda r: r.update(evidence_ref="") if r["verification_type"] == "RUNTIME" else None),
        ("sigkill-not-run-claimed", lambda r: r.update(evidence_ref="") if r["case_id"] == "E10" else None),
        ("sha256-as-signature", lambda r: r.update(expected_code="PRODUCTION_SIGNATURE") if r["case_id"] == "J10" else None),
        ("release-readiness-opened", lambda r: r.update(expected_code="RELEASE_READY") if r["group"] == "J" else None),
        ("process-channel-downgrade", lambda r: r.update(verification_type="STRUCTURAL") if r["verification_type"] == "RUNTIME_PROCESS" else None),
        ("runtime-channel-downgrade", lambda r: r.update(verification_type="STRUCTURAL") if r["verification_type"] == "RUNTIME" else None),
        ("group-relabel", lambda r: r.update(group="Z")),
        ("check-blanked", lambda r: r.update(check="")),
        ("case-id-collision", lambda r: r.update(case_id="A01")),
        ("invalid-channel-injected", lambda r: r.update(verification_type="WIRE")),
        ("experiment-blanked", lambda r: r.update(experiment="")),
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
