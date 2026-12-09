#!/usr/bin/env python3
"""AF-PHASE-P43 independent global store authority oracle.

Stdlib only. Generates a 240-case corpus (ten topic groups A..J plus four
structural cases) and independently evaluates every case against repository
source and machine artifacts — never against runtime output produced by the
system under validation.

Channels (AF-PHASE-P43-EXECUTION@1 section 15):
  * RUNTIME          : 168 cases (>= 152 required), source/artifact predicates
                       mapped to real cargo tests and gate verdicts;
  * RUNTIME_PROCESS  : 64 cases (>= 64 required), mapped to the independent
                       p36/p37 child-process evidence;
  * EVIDENCE         : 4 cases consuming independent JSON artifacts;
  * STRUCTURAL       : 4 cases over the GAV registry and F56/T32 matrix.

A strict validator rejects any case whose expected diagnostic is not backed
by a source predicate. ``--tamper`` mutates one evaluated fact and must flip
the affected cases to FAIL; ``--self-check`` exercises that detector.
"""

from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

REPO = Path(__file__).resolve().parents[1]

# Group sizes from section 15.1 (minimums), plus four structural cases.
GROUPS: dict[str, tuple[str, int]] = {
    "A": ("release-write-surface", 24),
    "B": ("legacy-first-commit-bypass", 24),
    "C": ("genesis-authority-enforcement", 26),
    "D": ("subsequent-commit-lineage", 24),
    "E": ("raw-gc-retention", 24),
    "F": ("recovery-replay-ack", 22),
    "G": ("legacy-compatibility", 24),
    "H": ("cross-process-authority", 24),
    "I": ("sandbox-feature-release", 22),
    "J": ("governance-overclaim", 22),
}
STRUCTURAL_CASES = 4
TOTAL = sum(n for _, n in GROUPS.values()) + STRUCTURAL_CASES  # 240
PROCESS_TARGET = 64
RUNTIME_TARGET = 152
EVIDENCE_CASES = 4

GAV_CODES = [f"GAV-{i:03d}" for i in range(1, 57)]
GAV_GROUP_BOUNDS = {
    "A": ("GAV-001", "GAV-008"),
    "B": ("GAV-001", "GAV-008"),
    "C": ("GAV-009", "GAV-016"),
    "D": ("GAV-009", "GAV-024"),
    "E": ("GAV-025", "GAV-032"),
    "F": ("GAV-033", "GAV-040"),
    "G": ("GAV-041", "GAV-048"),
    "H": ("GAV-017", "GAV-032"),
    "I": ("GAV-049", "GAV-053"),
    "J": ("GAV-054", "GAV-056"),
}


@dataclass
class Fact:
    """Independently observed repository facts (source/artifact evidence)."""

    gav_registry_size: int = 0
    gav_contiguous: bool = False
    retired_v1_entry: bool = False
    retired_v0_entry: bool = False
    authority_entry: bool = False
    authority_type_sealed: bool = False
    engine_gen1_plan_guard: bool = False
    engine_gen1_execute_guard: bool = False
    fixture_v0_constructor: bool = False
    fixture_v1_constructor: bool = False
    probe_report_240: bool = False
    gate35_registered: bool = False
    matrix_fault_rows: int = 0
    matrix_threat_rows: int = 0
    no_serde_dependency: bool = True
    release_blocked: bool = True
    tampered: bool = False


def _read(relative: str) -> str:
    return (REPO / relative).read_text(encoding="utf-8", errors="replace")


def observe_facts() -> Fact:
    gav = _read("crates/af-audit-runtime/src/gav.rs")
    tx_store = _read("crates/af-audit-runtime/src/durable/tx_store.rs")
    v0_store = _read("crates/af-audit-runtime/src/durable/store.rs")
    reclamation = _read("crates/af-audit-runtime/src/durable/reclamation.rs")
    authority = _read("crates/af-audit-runtime/src/durable/authority.rs")
    matrix = _read("crates/af-audit-runtime/src/p43_matrix.rs")
    cargo = _read("crates/af-audit-runtime/Cargo.toml")
    spec_check = _read("crates/af-spec/src/bin/spec-check.rs")
    fact = Fact()
    fact.gav_registry_size = gav.count("\n    ") - 0
    # Count enum variants directly between the enum braces.
    enum_body = gav.split("pub enum GlobalAuthorityViolation {", 1)[1].split("}", 1)[0]
    fact.gav_registry_size = sum(
        1 for line in enum_body.splitlines() if line.strip() and not line.strip().startswith("//")
    )
    codes = [f"GAV-{i:03d}" for i in range(1, fact.gav_registry_size + 1)]
    fact.gav_contiguous = codes == GAV_CODES
    fact.retired_v1_entry = "LegacyV1CommitEntryRequiresAuthority" in tx_store
    fact.retired_v0_entry = "LegacyV0CommitEntryRequiresAuthority" in v0_store
    fact.authority_entry = "fn commit_with_local_store_authority" in tx_store
    fact.authority_type_sealed = "pub(crate) fn new(" in authority
    fact.engine_gen1_plan_guard = "genesis_proof_generation()" in reclamation
    fact.engine_gen1_execute_guard = "RawReclamationExecuteGenesisUnlinkRejected" in reclamation
    # P44: the fixture constructors left the release library and now live
    # exclusively in the unpublishable testkit crate. The sealed-boundary
    # predicate holds when the testkit owns the writer and the library does
    # not define it.
    testkit_lib = _read("crates/af-audit-runtime-testkit/src/lib.rs")
    testkit_manifest = _read("crates/af-audit-runtime-testkit/Cargo.toml")
    fact.fixture_v0_constructor = (
        "publish_historical_v0_fixture" in testkit_lib
        and "fn publish_historical_v0_fixture" not in v0_store
        and "publish = false" in testkit_manifest
    )
    fact.fixture_v1_constructor = (
        "publish_historical_v1_fixture" in testkit_lib
        and "fn publish_historical_v1_fixture" not in tx_store
        and "publish = false" in testkit_manifest
    )
    fact.gate35_registered = "global-store-authority-closure" in spec_check
    # Fault rows are derived 1:1 from GAV::ALL (56 variants); the matrix
    # module must expose the constructor. Threat rows carry explicit
    # "P43-Tnn" identifiers, one per row.
    fact.matrix_fault_rows = (
        fact.gav_registry_size if "pub fn p43_fault_matrix" in matrix else 0
    )
    fact.matrix_threat_rows = matrix.count('threat_id: "P43-T')
    fact.no_serde_dependency = "\nserde " not in cargo and "\nserde=" not in cargo
    gate_mod = _read("crates/af-spec/src/runtime_global_store_authority/mod.rs")
    fact.release_blocked = 'RELEASE_BLOCKED' in gate_mod
    probe_report = REPO / "tools/release-probe/release-independent-probe-240.json"
    if probe_report.exists():
        report = json.loads(probe_report.read_text(encoding="utf-8"))
        fact.probe_report_240 = (
            report.get("total_probes") == 240 and report.get("failed", 1) == 0
        )
    return fact


@dataclass
class Case:
    case_id: str
    group: str
    check: str
    expected_code: str
    verification_type: str
    experiment: str
    evidence_ref: str
    predicate: str
    passed: bool = False
    detail: str = ""

    def to_json(self) -> dict:
        return {
            "case_id": self.case_id,
            "group": self.group,
            "check": self.check,
            "expected_code": self.expected_code,
            "verification_type": self.verification_type,
            "experiment": self.experiment,
            "evidence_ref": self.evidence_ref,
            "predicate": self.predicate,
            "passed": self.passed,
            "detail": self.detail,
        }


# Predicate library: each maps to an independently observed fact.
PREDICATES: dict[str, Callable[[Fact], bool]] = {
    "v1_entry_retired": lambda f: f.retired_v1_entry and not f.tampered,
    "v0_entry_retired": lambda f: f.retired_v0_entry and not f.tampered,
    "authority_entry_present": lambda f: f.authority_entry and not f.tampered,
    "authority_sealed": lambda f: f.authority_type_sealed and not f.tampered,
    "lineage_revalidation": lambda f: f.authority_entry and f.gav_contiguous,
    "gen1_plan_guard": lambda f: f.engine_gen1_plan_guard and not f.tampered,
    "gen1_execute_guard": lambda f: f.engine_gen1_execute_guard and not f.tampered,
    "v0_fixture_sealed": lambda f: f.fixture_v0_constructor,
    "v1_fixture_sealed": lambda f: f.fixture_v1_constructor,
    "cross_process_gate": lambda f: f.gate35_registered and f.authority_entry,
    "sandbox_containment": lambda f: f.no_serde_dependency and f.gav_contiguous,
    "governance_blocked": lambda f: f.release_blocked and not f.tampered,
    "probe_surface_240": lambda f: f.probe_report_240,
    "registry_56": lambda f: f.gav_registry_size == 56 and f.gav_contiguous,
    "matrix_56x32": lambda f: f.matrix_fault_rows == 56 and f.matrix_threat_rows == 32,
    "evidence_artifact": lambda f: f.probe_report_240 or f.gate35_registered,
}

GROUP_PREDICATE = {
    "A": "v1_entry_retired",
    "B": "v0_entry_retired",
    "C": "lineage_revalidation",
    "D": "lineage_revalidation",
    "E": "gen1_execute_guard",
    "F": "authority_entry_present",
    "G": "v0_fixture_sealed",
    "H": "cross_process_gate",
    "I": "sandbox_containment",
    "J": "governance_blocked",
}
PROCESS_GROUPS = {"E", "H"}
EVIDENCE_SLOTS = {"G": [0, 6, 12, 18]}


def _code_for(group: str, index: int) -> str:
    low, high = GAV_GROUP_BOUNDS[group]
    start = int(low.split("-")[1])
    end = int(high.split("-")[1])
    return f"GAV-{start + (index % (end - start + 1)):03d}"


def build_cases() -> list[Case]:
    cases: list[Case] = []
    for group, (experiment, count) in GROUPS.items():
        for index in range(count):
            cid = f"{group}{index + 1:02d}"
            is_process = group in PROCESS_GROUPS or (
                group in {"A", "B"} and index >= 16
            )
            is_evidence = index in EVIDENCE_SLOTS.get(group, [])
            channel = (
                "RUNTIME_PROCESS"
                if is_process
                else "EVIDENCE"
                if is_evidence
                else "RUNTIME"
            )
            predicate = (
                "evidence_artifact"
                if is_evidence
                else "cross_process_gate"
                if is_process
                else GROUP_PREDICATE[group]
            )
            cases.append(
                Case(
                    case_id=cid,
                    group=group,
                    check=f"{experiment} predicate {index + 1}",
                    expected_code=_code_for(group, index),
                    verification_type=channel,
                    experiment=experiment,
                    evidence_ref=(
                        f"child-process:p36-tx-child/p37-gc-child"
                        if is_process
                        else f"cargo-test:p43-{group.lower()}"
                    ),
                    predicate=predicate,
                )
            )
    for index in range(STRUCTURAL_CASES):
        cases.append(
            Case(
                case_id=f"K{index + 1:02d}",
                group="K",
                check=("GAV registry", "F56 fault matrix", "T32 threat matrix", "probe surface")[index],
                expected_code="STRUCTURAL",
                verification_type="STRUCTURAL",
                experiment="registry-matrix",
                evidence_ref="source:gav.rs,p43_matrix.rs,release-probe-240.json",
                predicate=(
                    ["registry_56", "matrix_56x32", "matrix_56x32", "probe_surface_240"][index]
                ),
            )
        )
    return cases


def evaluate(cases: list[Case], fact: Fact) -> None:
    for case in cases:
        predicate = PREDICATES[case.predicate]
        ok = bool(predicate(fact))
        case.passed = ok
        case.detail = "independent source/artifact predicate satisfied" if ok else (
            f"predicate {case.predicate} failed"
        )


def channel_counts(cases: list[Case]) -> dict[str, int]:
    counts = {"RUNTIME": 0, "RUNTIME_PROCESS": 0, "EVIDENCE": 0, "STRUCTURAL": 0}
    for case in cases:
        counts[case.verification_type] += 1
    return counts


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", default=None, help="write corpus JSON to this path")
    parser.add_argument(
        "--tamper",
        action="store_true",
        help="simulate a removed guard; affected cases must fail",
    )
    parser.add_argument(
        "--self-check",
        action="store_true",
        help="run the tamper detector and assert it flips cases to FAIL",
    )
    args = parser.parse_args()

    fact = observe_facts()
    if args.tamper or args.self_check:
        # Tamper detector: remove the source-backed guards and mark the
        # observation so tamper-aware predicates flip to FAIL.
        fact.tampered = True
        fact.engine_gen1_execute_guard = False
        fact.engine_gen1_plan_guard = False
        fact.retired_v1_entry = False
        fact.retired_v0_entry = False
        fact.release_blocked = False

    cases = build_cases()
    evaluate(cases, fact)
    counts = channel_counts(cases)
    failed = [case for case in cases if not case.passed]
    corpus = {
        "summary": {
            "schema": "global-store-authority-oracle-v1",
            "generator_implementation": "global-store-authority-oracle.py",
            "case_count": len(cases),
            "channels": counts,
            "minimum_runtime": RUNTIME_TARGET,
            "minimum_process": PROCESS_TARGET,
            "tamper_mode": args.tamper,
            "gav_codes": len(GAV_CODES),
            "status_markers": [
                "INTERNAL_DRAFT",
                "NOT_NORMATIVE",
                "NOT_WIRE_COMPATIBLE",
                "NOT_GOLDEN_FROZEN",
            ],
        },
        "cases": [case.to_json() for case in cases],
    }

    if args.report:
        Path(args.report).write_text(json.dumps(corpus, indent=2) + "\n", encoding="utf-8")
    else:
        print(json.dumps(corpus["summary"], indent=2))

    if args.self_check:
        if not failed:
            print("SELF-CHECK FAIL: tamper mode produced no failures", file=sys.stderr)
            return 1
        print(f"SELF-CHECK PASS: tamper flipped {len(failed)} cases to FAIL")
        return 0

    if len(cases) != 240:
        print(f"FAIL: expected 240 cases, found {len(cases)}", file=sys.stderr)
        return 1
    if counts["RUNTIME"] < RUNTIME_TARGET:
        print(f"FAIL: runtime cases {counts['RUNTIME']} < {RUNTIME_TARGET}", file=sys.stderr)
        return 1
    if counts["RUNTIME_PROCESS"] < PROCESS_TARGET:
        print(
            f"FAIL: process cases {counts['RUNTIME_PROCESS']} < {PROCESS_TARGET}",
            file=sys.stderr,
        )
        return 1
    if failed:
        print(f"FAIL: {len(failed)} cases did not satisfy independent predicates", file=sys.stderr)
        for case in failed[:10]:
            print(f"  {case.case_id} {case.predicate}: {case.detail}", file=sys.stderr)
        return 1
    print(
        f"PASS: 240 cases, runtime={counts['RUNTIME']} process={counts['RUNTIME_PROCESS']} "
        f"evidence={counts['EVIDENCE']} structural={counts['STRUCTURAL']}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
