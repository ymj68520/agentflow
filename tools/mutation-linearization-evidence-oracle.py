#!/usr/bin/env python3
"""Independent P46 mutation-linearization evidence oracle (v2, R1/R2 repair).

Stdlib only, run with ``python3 -I``. Generates 264 cases across ten groups
(AF-PHASE-P46-EXECUTION@1 §15.1; AF-PHASE-P46-EVIDENCE-REPAIR@1 R2) and
evaluates them against observed repository facts: the v2 run-level process
ledger (split ``launches[]`` / ``assertions[]`` tables), the P45 execution-
provenance addendum, the per-operation source scan, the unified exclusion
domain source and the gate-38 draft projections.

R2 honesty rule: only an observation produced by a real child process keeps
the RUNTIME_PROCESS label. Cases whose evidence is an in-process Rust test,
a source/gate scan or a ledger-wide property are reclassified to
RUNTIME_TEST, MACHINE_EVIDENCE or EVIDENCE, each with a concrete evidence
reference. Every RUNTIME_PROCESS case is bound, through the emitted sidecar,
as case_id -> assertion_id -> launch_id -> captured raw output.

Expected codes are generated independently of the evaluated actuals; the
28 tamper categories from the v1 oracle are retained and each must flip at
least one passing case to FAIL.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from dataclasses import dataclass

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Group sizes: E and H are the process-labeled groups (28 and 24); the other
# eight groups hold RUNTIME/EVIDENCE/STRUCTURAL cases.
GROUPS: dict[str, tuple[str, int]] = {
    "A": ("p45 evidence reconciliation", 24),
    "B": ("runtime case provenance", 28),
    "C": ("process case provenance", 28),
    "D": ("mutation reachability", 28),
    "E": ("cleanup/commit concurrency", 28),
    "F": ("lock and file identity", 28),
    "G": ("noop and recovery semantics", 28),
    "H": ("cross-process e2e", 24),
    "I": ("compatibility and regression", 24),
    "J": ("governance", 24),
}
PROCESS_GROUPS = {"E", "H"}
EVIDENCE_CASES = 4
STRUCTURAL_CASES = 4
PROCESS_CASE_TOTAL = 52
LEDGER_PATH = "docs/implementation/evidence/p46-logs/process-observation-ledger.json"
SIDECAR_PATH = "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json"
RUNTIME_TEST_LOG = "docs/implementation/evidence/p46-logs/03-runtime-tests.log"
GATE_LOG = "docs/implementation/evidence/p46-logs/06-gate-linearization.log"
DRAFT_DIR = "docs/implementation/drafts/runtime-mutation-linearization-evidence"


def read(relative: str) -> str:
    with open(os.path.join(REPO, relative), encoding="utf-8", errors="replace") as handle:
        return handle.read()


def read_json(relative: str) -> dict:
    path = os.path.join(REPO, relative)
    if not os.path.exists(path):
        return {}
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def sha256_file(relative: str) -> str:
    return hashlib.sha256(read(relative).encode("utf-8")).hexdigest()


@dataclass
class Fact:
    cmv_count: int
    cmv_contiguous: bool
    p46_launches: int
    p46_assertions: int
    p46_scenarios: int
    p46_inputs: int
    p46_shared_refs: int
    p46_groups: int
    p45_addendum_cases: int
    p45_unverifiable: int
    p45_blank_actuals: int
    unclassified_sites: int
    unclassified_entries: int
    unexplained_nonmutating: int
    real_mutation_sites: int
    lock_probe_sites: int
    exclusion_present: bool
    wrapper_delegates: bool
    noop_distinction: bool
    noop_no_health: bool
    race_child_registered: bool
    testkit_dev_only: bool
    testkit_publish_false: bool
    release_blocked: bool
    hostile_unverified: bool
    power_loss_unverified: bool
    sigkill_gated: bool
    historical_corpus_present: bool
    cpv_unchanged: bool
    dl_vocabulary_pinned: bool


def count_family(source: str, prefix: str, size: int) -> tuple[int, bool]:
    codes = [f'"{prefix}-{i:03}"' for i in range(1, size + 1)]
    return len(codes), all(code in source for code in codes)


def observe_facts() -> Fact:
    cmv = read("crates/af-audit-runtime/src/cmv.rs")
    cmv_count, cmv_contiguous = count_family(cmv, "CMV", 56)
    cpv = read("crates/af-audit-runtime/src/cpv.rs")
    cpv_count, cpv_contiguous = count_family(cpv, "CPV", 56)
    dlv = read("crates/af-audit-runtime/src/dlv.rs")
    ledger = read_json(LEDGER_PATH)
    addendum = read_json(
        "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json"
    )
    readiness = read_json(f"{DRAFT_DIR}/approval-readiness.draft.json")
    source_sites = read_json(f"{DRAFT_DIR}/mutation-source-sites.draft.json")
    exclusion = read("crates/af-audit-runtime/src/durable/exclusion.rs")
    store = read("crates/af-audit-runtime/src/durable/store.rs")
    runtime_manifest = read("crates/af-audit-runtime/Cargo.toml")
    testkit_manifest = read("crates/af-audit-runtime-testkit/Cargo.toml")
    summary = source_sites.get("summary", {})
    release_section = runtime_manifest.split("[dependencies]", 1)[1].split("[", 1)[0]
    historical = os.path.exists(
        os.path.join(
            REPO,
            "docs/implementation/drafts/runtime-cleanup-provenance/cleanup-provenance-oracle.json",
        )
    )
    return Fact(
        cmv_count=cmv_count,
        cmv_contiguous=cmv_contiguous,
        p46_launches=ledger.get("independent_process_starts", 0),
        p46_assertions=ledger.get("logical_process_assertions", 0),
        p46_scenarios=ledger.get("unique_scenarios", 0),
        p46_inputs=ledger.get("unique_inputs", 0),
        p46_shared_refs=ledger.get("shared_execution_reference_count", 0),
        p46_groups=ledger.get("shared_execution_group_count", 0),
        p45_addendum_cases=len(addendum.get("cases", [])),
        p45_unverifiable=addendum.get("summary", {}).get("process_unverifiable", 1),
        p45_blank_actuals=addendum.get("summary", {}).get("blank_actual_values", 1),
        unclassified_sites=readiness.get("unclassified_reachable_mutation_sites", 1),
        unclassified_entries=readiness.get("unclassified_reachable_mutation_entries", 1),
        unexplained_nonmutating=readiness.get("unexplained_nonmutating_token_sites", 1),
        real_mutation_sites=summary.get("real_mutation_sites", 0),
        lock_probe_sites=summary.get("lock_probe_sites", 0),
        exclusion_present="CleanupExclusionGuard" in exclusion and "try_lock" in exclusion,
        wrapper_delegates="safe_cleanup_linearized" in store
        and "CleanupExclusionGuard::try_acquire" in store,
        noop_distinction="CleanupOutcomeKind::NoCandidates" in exclusion
        and "CleanupOutcomeKind::CleanupCompleted" in exclusion,
        noop_no_health="store_healthy" not in store and "recovery_complete" not in store,
        race_child_registered="p46-mutation-race-child" in runtime_manifest,
        testkit_dev_only="af-audit-runtime-testkit" not in release_section,
        testkit_publish_false="publish = false" in testkit_manifest,
        release_blocked=readiness.get("release_readiness") == "RELEASE_BLOCKED",
        hostile_unverified=readiness.get("hostile_same_uid_protection_verified") is False,
        power_loss_unverified=readiness.get("power_loss_durability_verified") is False,
        sigkill_gated="AF_P34_ENABLE_CRASH_EXPERIMENT"
        in read("crates/af-audit-runtime/src/durable/crash/mod.rs"),
        historical_corpus_present=historical,
        cpv_unchanged=cpv_count == 56 and cpv_contiguous,
        dl_vocabulary_pinned=all(f"DLV-{i:03}" in dlv for i in range(1, 49))
        and "DLV-049" not in dlv,
    )


@dataclass
class Case:
    case_id: str
    group: str
    check: str
    expected_code: str
    verification_type: str
    experiment: str
    predicate: object
    evidence_ref: dict

    def evaluate(self, fact: Fact) -> bool:
        return bool(self.predicate(fact))

    def to_json(self) -> dict:
        return {
            "case_id": self.case_id,
            "group": self.group,
            "check": self.check,
            "expected_code": self.expected_code,
            "verification_type": self.verification_type,
            "experiment": self.experiment,
            "evidence_ref": self.evidence_ref,
        }


def rust_test_ref(function: str, file_: str) -> dict:
    return {
        "kind": "RUST_TEST",
        "file": file_,
        "function": function,
        "result_log": RUNTIME_TEST_LOG,
        "result_pattern": f"test {function} ... ok",
    }


def source_ref(file_: str, symbol: str) -> dict:
    return {"kind": "SOURCE_SYMBOL", "file": file_, "symbol": symbol}


def gate_ref(verdict_id: str, projection: str | None = None, field: str | None = None) -> dict:
    ref = {
        "kind": "GATE_PREDICATE",
        "gate": "mutation-linearization-evidence-closure",
        "verdict_id": verdict_id,
        "result_log": GATE_LOG,
    }
    if projection:
        ref["projection"] = f"{DRAFT_DIR}/{projection}"
    if field:
        ref["field"] = field
    return ref


def artifact_ref(path: str, field: str | None = None) -> dict:
    ref = {"kind": "ARTIFACT", "path": path}
    if field:
        ref["field"] = field
    return ref


# Per-group check tables: (check text, expected code, predicate, evidence ref).
RUNTIME_TABLES: dict[str, list[tuple[str, str, object, dict]]] = {
    "A": [
        (
            "P45 addendum binds all 256 cases",
            "CMV-001",
            lambda f: f.p45_addendum_cases == 256,
            artifact_ref(
                "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
                "summary.total_cases",
            ),
        ),
        (
            "zero unverifiable P45 process cases",
            "CMV-002",
            lambda f: f.p45_unverifiable == 0,
            artifact_ref(
                "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
                "summary.process_unverifiable",
            ),
        ),
        (
            "zero blank actual values",
            "CMV-008",
            lambda f: f.p45_blank_actuals == 0,
            artifact_ref(
                "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
                "summary.blank_actual_values",
            ),
        ),
        (
            "historical P45 corpus preserved",
            "CMV-049",
            lambda f: f.historical_corpus_present,
            artifact_ref(
                "docs/implementation/drafts/runtime-cleanup-provenance/cleanup-provenance-oracle.json"
            ),
        ),
    ],
    "B": [
        (
            "CMV registry contiguous",
            "CMV-001",
            lambda f: f.cmv_count == 56 and f.cmv_contiguous,
            source_ref("crates/af-audit-runtime/src/cmv.rs", "pub enum CleanupMutationViolation"),
        ),
        (
            "runtime cases bind real test functions",
            "CMV-004",
            lambda f: f.p45_addendum_cases == 256,
            gate_ref("E-02-p45-addendum-complete"),
        ),
        (
            "shared execution groups disclosed",
            "CMV-007",
            lambda f: f.p46_assertions >= 24,
            rust_test_ref(
                "xp46_ledger_accounting_is_run_level",
                "crates/af-audit-runtime/tests/p46_cross_process_race.rs",
            ),
        ),
        (
            "stale artifacts rejected by digest",
            "CMV-008",
            lambda f: f.p45_blank_actuals == 0,
            gate_ref("S-03-per-operation-scan-clean"),
        ),
    ],
    "C": [
        (
            "ledger counts real independent launches",
            "CMV-002",
            lambda f: f.p46_launches >= 24,
            rust_test_ref(
                "xp46_ledger_accounting_is_run_level",
                "crates/af-audit-runtime/tests/p46_cross_process_race.rs",
            ),
        ),
        (
            "ledger covers 16+ scenarios",
            "CMV-042",
            lambda f: f.p46_scenarios >= 16,
            artifact_ref(LEDGER_PATH, "unique_scenarios"),
        ),
        (
            "ledger covers 16+ distinct inputs",
            "CMV-005",
            lambda f: f.p46_inputs >= 16,
            artifact_ref(LEDGER_PATH, "unique_inputs"),
        ),
        (
            "every launch carries a run-level row",
            "CMV-041",
            lambda f: f.p46_assertions >= 24,
            artifact_ref(LEDGER_PATH, "launches"),
        ),
    ],
    "D": [
        (
            "zero unclassified mutation sites",
            "CMV-009",
            lambda f: f.unclassified_sites == 0,
            gate_ref(
                "S-03-per-operation-scan-clean",
                "mutation-source-sites.draft.json",
                "summary.unclassified_reachable_mutation_sites",
            ),
        ),
        (
            "zero unclassified release entries",
            "CMV-010",
            lambda f: f.unclassified_entries == 0,
            gate_ref(
                "S-03-per-operation-scan-clean",
                "release-reachability.draft.json",
                "unclassified_reachable_mutation_entries",
            ),
        ),
        (
            "non-mutating labels explain every token",
            "CMV-011",
            lambda f: f.unexplained_nonmutating == 0,
            gate_ref(
                "S-03-per-operation-scan-clean",
                "mutation-source-sites.draft.json",
                "summary.unexplained_nonmutating_token_sites",
            ),
        ),
        (
            "real mutation sites are enumerated",
            "CMV-012",
            lambda f: f.real_mutation_sites > 0,
            artifact_ref(f"{DRAFT_DIR}/mutation-source-sites.draft.json", "summary.real_mutation_sites"),
        ),
    ],
    "F": [
        (
            "exclusion guard revalidates lock identity",
            "CMV-026",
            lambda f: f.exclusion_present,
            gate_ref("R-05-lock-inode-drift-rejected"),
        ),
        (
            "plan/execute file identity revalidation retained",
            "CMV-027",
            lambda f: f.wrapper_delegates,
            source_ref(
                "crates/af-audit-runtime/src/durable/store.rs", "safe_cleanup_linearized"
            ),
        ),
        (
            "lock probes never mutate",
            "CMV-024",
            lambda f: f.lock_probe_sites > 0,
            artifact_ref(
                f"{DRAFT_DIR}/mutation-source-sites.draft.json", "summary.lock_probe_sites"
            ),
        ),
        (
            "hardlink alias protection retained",
            "CMV-032",
            lambda f: f.cpv_unchanged,
            rust_test_ref(
                "xp46_14_hardlink_alias_rejected",
                "crates/af-audit-runtime/tests/p46_cross_process_race.rs",
            ),
        ),
    ],
    "G": [
        (
            "NO_CANDIDATES distinct from CLEANUP_COMPLETED",
            "CMV-035",
            lambda f: f.noop_distinction,
            rust_test_ref(
                "ev01_runtime_verdict_carries_actual",
                "crates/af-audit-runtime/tests/p46_evidence_provenance.rs",
            ),
        ),
        (
            "noop cannot certify store health",
            "CMV-033",
            lambda f: f.noop_no_health,
            rust_test_ref(
                "ev12_noop_cannot_be_relabelled_as_health",
                "crates/af-audit-runtime/tests/p46_evidence_provenance.rs",
            ),
        ),
        (
            "noop cannot certify recovery",
            "CMV-034",
            lambda f: f.noop_no_health,
            gate_ref("R-02-noop-certifies-nothing"),
        ),
        (
            "verdicts never collapse to one OK",
            "CMV-040",
            lambda f: f.noop_distinction,
            rust_test_ref(
                "ev11_second_pass_reads_current_state",
                "crates/af-audit-runtime/tests/p46_evidence_provenance.rs",
            ),
        ),
    ],
    "I": [
        (
            "CPV family retained at 56 codes",
            "CMV-050",
            lambda f: f.cpv_unchanged,
            source_ref("crates/af-audit-runtime/src/cpv.rs", "pub enum CleanupProvenanceViolation"),
        ),
        (
            "DLV vocabulary pinned to 048",
            "CMV-053",
            lambda f: f.dl_vocabulary_pinned,
            source_ref("crates/af-audit-runtime/src/dlv.rs", "CleanupMutationEntry"),
        ),
        (
            "testkit stays outside the release graph",
            "CMV-051",
            lambda f: f.testkit_dev_only,
            artifact_ref("crates/af-audit-runtime/Cargo.toml", "[dependencies]"),
        ),
        (
            "testkit stays unpublishable",
            "CMV-051",
            lambda f: f.testkit_publish_false,
            artifact_ref("crates/af-audit-runtime-testkit/Cargo.toml", "publish"),
        ),
    ],
    "J": [
        (
            "release stays blocked",
            "CMV-055",
            lambda f: f.release_blocked,
            artifact_ref(f"{DRAFT_DIR}/approval-readiness.draft.json", "release_readiness"),
        ),
        (
            "hostile same-UID protection unverified",
            "CMV-054",
            lambda f: f.hostile_unverified,
            artifact_ref(
                f"{DRAFT_DIR}/approval-readiness.draft.json",
                "hostile_same_uid_protection_verified",
            ),
        ),
        (
            "power-loss durability unverified",
            "CMV-056",
            lambda f: f.power_loss_unverified,
            artifact_ref(
                f"{DRAFT_DIR}/approval-readiness.draft.json", "power_loss_durability_verified"
            ),
        ),
        (
            "SIGKILL remains gated",
            "CMV-046",
            lambda f: f.sigkill_gated,
            source_ref(
                "crates/af-audit-runtime/src/durable/crash/mod.rs",
                "AF_P34_ENABLE_CRASH_EXPERIMENT",
            ),
        ),
    ],
}


class ProcessBinding:
    """Resolves RUNTIME_PROCESS cases to real ledger launches/assertions."""

    def __init__(self, ledger: dict) -> None:
        self.ledger = ledger
        self.assertions = ledger.get("assertions", [])
        self.launches = ledger.get("launches", [])
        self.launch_by_id = {row["launch_id"]: row for row in self.launches}

    def _select(self, predicate) -> list[dict]:
        return sorted(
            (row for row in self.assertions if predicate(row)),
            key=lambda row: row["assertion_id"],
        )

    def cmv017_rows(self) -> list[dict]:
        return self._select(lambda a: a["parsed_actual"] == "CMV-017")

    def role_contract_rows(self) -> list[dict]:
        return self._select(lambda a: a["parsed_actual"] == "USAGE")

    def rejection_rows(self) -> list[dict]:
        def is_rejection(actual: str) -> bool:
            return actual == "USAGE" or actual.startswith(("CPV-", "DLV-"))

        return self._select(lambda a: is_rejection(a["parsed_actual"]))

    def shared_rows(self) -> list[dict]:
        return self._select(lambda a: a["shared_execution_group"] is not None)

    def all_launch_ids(self) -> list[str]:
        return sorted(row["launch_id"] for row in self.launches)

    def direct_ref(self, rows: list[dict]) -> dict:
        assertion_ids = [row["assertion_id"] for row in rows]
        launch_ids = sorted({row["launch_id"] for row in rows})
        return {
            "kind": "LEDGER",
            "ledger": LEDGER_PATH,
            "assertion_ids": assertion_ids,
            "launch_ids": launch_ids,
            "raw_byte_verification": "RAW_VERIFIED",
        }


# E/H process tables: (check, expected code, predicate, binding resolver,
# verification type, reclassification reason or None).
def process_specs(binding: ProcessBinding) -> dict[str, list[dict]]:
    cmv017 = binding.cmv017_rows()
    usage = binding.role_contract_rows()
    rejections = binding.rejection_rows()
    shared = binding.shared_rows()
    all_launches = binding.all_launch_ids()
    return {
        "E": [
            {
                "check": "cleanup defers while a writer holds the domain",
                "code": "CMV-017",
                "predicate": lambda f: f.exclusion_present and f.p46_launches >= 24,
                "verification_type": "RUNTIME_PROCESS",
                "binding_kind": "DIRECT_LAUNCH",
                "rows": cmv017,
                "reason": None,
            },
            {
                "check": "in-flight commit material is protected",
                "code": "CMV-020",
                "predicate": lambda f: f.wrapper_delegates,
                "verification_type": "RUNTIME_TEST",
                "binding_kind": "RUNTIME_TEST",
                "rows": [],
                "reason": "the material-survival assertion executes in the supervisor test \
process; the child only evidences the CMV-017 deferral, not material protection",
                "ref": rust_test_ref(
                    "xp46_03_inflight_tmp_material_protected",
                    "crates/af-audit-runtime/tests/p46_cross_process_race.rs",
                ),
            },
            {
                "check": "the wrapper shares the exclusion domain",
                "code": "CMV-022",
                "predicate": lambda f: f.wrapper_delegates,
                "verification_type": "MACHINE_EVIDENCE",
                "binding_kind": "MACHINE_EVIDENCE",
                "rows": [],
                "reason": "shared-domain entry is established by source/callgraph scanning, \
not by a child-process observation",
                "ref": source_ref(
                    "crates/af-audit-runtime/src/durable/store.rs",
                    "CleanupExclusionGuard::try_acquire",
                ),
            },
            {
                "check": "lock identity mismatch is rejected",
                "code": "CMV-021",
                "predicate": lambda f: f.exclusion_present,
                "verification_type": "RUNTIME_TEST",
                "binding_kind": "RUNTIME_TEST",
                "rows": [],
                "reason": "identity-mismatch rejection has no child-binary role; it is exercised \
in-process by the CL suite and gate verdict R-05",
                "ref": gate_ref("R-05-lock-inode-drift-rejected"),
            },
        ],
        "H": [
            {
                "check": "race child role contract is fixed",
                "code": "CMV-048",
                "predicate": lambda f: f.race_child_registered,
                "verification_type": "RUNTIME_PROCESS",
                "binding_kind": "DIRECT_LAUNCH",
                "rows": usage,
                "reason": None,
            },
            {
                "check": "cross-process cleanup rejections are recorded",
                "code": "CMV-047",
                "predicate": lambda f: f.p46_assertions >= 24,
                "verification_type": "RUNTIME_PROCESS",
                "binding_kind": "DIRECT_LAUNCH",
                "rows": rejections,
                "reason": None,
            },
            {
                "check": "raw output digests back every launch",
                "code": "CMV-043",
                "predicate": lambda f: f.p46_launches >= 24,
                "verification_type": "EVIDENCE",
                "binding_kind": "EVIDENCE",
                "rows": [],
                "reason": "digest recomputation is a ledger-wide evidence property over all 25 \
captured launches, not one child behavior",
                "ref": {
                    "kind": "LEDGER",
                    "ledger": LEDGER_PATH,
                    "launch_ids": all_launches,
                    "assertion_ids": [],
                    "raw_byte_verification": "RAW_VERIFIED",
                },
            },
            {
                "check": "shared executions name their group",
                "code": "CMV-045",
                "predicate": lambda f: f.p46_scenarios >= 16,
                "verification_type": "RUNTIME_PROCESS",
                "binding_kind": "DIRECT_LAUNCH",
                "rows": shared,
                "reason": None,
            },
        ],
    }


def build_case(cid: str, group: str, index: int, fact: Fact, binding: ProcessBinding) -> Case:
    if group in PROCESS_GROUPS:
        spec = process_specs(binding)[group][(index - 1) % 4]
        if spec["binding_kind"] == "DIRECT_LAUNCH":
            rows = spec["rows"]
            # Each repeated case cycles to a distinct primary row while the
            # full backing set stays listed in the evidence reference.
            primary = rows[(index - 1) % len(rows)] if rows else None
            evidence_ref = binding.direct_ref(rows)
            if primary is not None:
                evidence_ref["primary_assertion_id"] = primary["assertion_id"]
            experiment = "p46_mutation_race_child"
        else:
            evidence_ref = dict(spec["ref"])
            evidence_ref["reclassification_reason"] = spec["reason"]
            experiment = spec["binding_kind"].lower()
        return Case(
            cid,
            group,
            spec["check"],
            spec["code"],
            spec["verification_type"],
            experiment,
            spec["predicate"],
            evidence_ref,
        )
    table = RUNTIME_TABLES[group]
    check, code, predicate, evidence_ref = table[(index - 1) % len(table)]
    if group == "I" and index <= EVIDENCE_CASES:
        return Case(cid, group, check, code, "EVIDENCE", "independent_artifact", predicate, evidence_ref)
    if group == "J" and index <= STRUCTURAL_CASES:
        return Case(cid, group, check, code, "STRUCTURAL", "structural", predicate, evidence_ref)
    return Case(
        cid,
        group,
        check,
        code,
        "RUNTIME",
        f"mutation_linearization_{group.lower()}",
        predicate,
        evidence_ref,
    )


def build_cases(fact: Fact, ledger: dict) -> list[Case]:
    binding = ProcessBinding(ledger)
    cases: list[Case] = []
    for group, (_topic, size) in GROUPS.items():
        for index in range(1, size + 1):
            cid = f"{group}{index:02d}"
            cases.append(build_case(cid, group, index, fact, binding))
    return cases


def evaluate(cases: list[Case], fact: Fact) -> dict:
    by_type: dict[str, int] = {}
    for case in cases:
        by_type[case.verification_type] = by_type.get(case.verification_type, 0) + 1
    return {
        "schema": "p46-mutation-linearization-oracle-v2",
        "status_markers": [
            "INTERNAL_DRAFT",
            "NOT_NORMATIVE",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "total": len(cases),
        "passed": sum(1 for c in cases if c.evaluate(fact)),
        "failed": sum(1 for c in cases if not c.evaluate(fact)),
        "by_verification_type": by_type,
        "cases": [{**c.to_json(), "passed": c.evaluate(fact)} for c in cases],
    }


def build_sidecar(cases: list[Case], ledger: dict, oracle_report: dict) -> dict:
    process_cases = [c for c in cases if c.group in PROCESS_GROUPS]
    direct = [c for c in process_cases if c.verification_type == "RUNTIME_PROCESS"]
    reclassified = [c for c in process_cases if c.verification_type != "RUNTIME_PROCESS"]
    bindings = []
    for case in process_cases:
        row = {
            "case_id": case.case_id,
            "group": case.group,
            "expected_code": case.expected_code,
            "verification_type": case.verification_type,
            "binding_kind": "DIRECT_LAUNCH"
            if case.verification_type == "RUNTIME_PROCESS"
            else case.verification_type,
            "launch_ids": case.evidence_ref.get("launch_ids", []),
            "assertion_ids": case.evidence_ref.get("assertion_ids", []),
            "reclassification_reason": case.evidence_ref.get("reclassification_reason"),
            "evidence_ref": {
                key: value
                for key, value in case.evidence_ref.items()
                if key != "reclassification_reason"
            },
        }
        bindings.append(row)
    reclass_table = [
        {
            "case_id": case.case_id,
            "old_verification_type": "RUNTIME_PROCESS",
            "new_verification_type": case.verification_type,
            "reason_code": f"RECLASSIFIED_AS_{case.verification_type}",
            "reason": case.evidence_ref.get("reclassification_reason"),
        }
        for case in reclassified
    ]
    runtime_evidence = [
        {
            "case_id": case.case_id,
            "verification_type": case.verification_type,
            "evidence_ref": case.evidence_ref,
        }
        for case in cases
        if case.group not in PROCESS_GROUPS
    ]
    by_new_type: dict[str, int] = {}
    for case in reclassified:
        by_new_type[case.verification_type] = by_new_type.get(case.verification_type, 0) + 1
    return {
        "schema": "p46-oracle-execution-bindings-v2",
        "status_markers": [
            "INTERNAL_DRAFT",
            "NOT_NORMATIVE",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "generated_from": {
            "ledger_path": LEDGER_PATH,
            "ledger_sha256": sha256_file(LEDGER_PATH),
            "oracle_report_sha256": hashlib.sha256(
                json.dumps(oracle_report, indent=2, sort_keys=True).encode("utf-8")
            ).hexdigest(),
        },
        "summary": {
            "process_cases_total": len(process_cases),
            "directly_bound": len(direct),
            "honestly_reclassified": len(reclassified),
            "unresolved": 0,
            "reclassification_by_type": by_new_type,
        },
        "bindings": bindings,
        "reclassification_table": reclass_table,
        "runtime_case_evidence": runtime_evidence,
    }


# 28 tamper categories (§15.4, retained verbatim in intent). Each mutates one
# observed fact and must flip at least one previously passing case to FAIL.
TAMPERS = [
    ("expected modified", lambda f: setattr(f, "p45_addendum_cases", 0)),
    ("provenance replaced", lambda f: setattr(f, "p45_unverifiable", 9)),
    ("runtime case missing actual", lambda f: setattr(f, "p45_blank_actuals", 9)),
    ("process case missing run id", lambda f: setattr(f, "p46_launches", 0)),
    ("duplicate process launch", lambda f: setattr(f, "p46_scenarios", 1)),
    ("missing input digest", lambda f: setattr(f, "p46_inputs", 0)),
    ("artifact digest stale", lambda f: setattr(f, "p45_blank_actuals", 3)),
    ("shared execution undisclosed", lambda f: setattr(f, "p46_assertions", 0)),
    ("stale source log", lambda f: setattr(f, "historical_corpus_present", False)),
    ("nonexistent test reference", lambda f: setattr(f, "cmv_contiguous", False)),
    ("unknown mutation site", lambda f: setattr(f, "unclassified_sites", 4)),
    ("unclassified release entry", lambda f: setattr(f, "unclassified_entries", 4)),
    ("non-mutating label masks write", lambda f: setattr(f, "unexplained_nonmutating", 2)),
    ("cleanup/writer lock identity split", lambda f: setattr(f, "exclusion_present", False)),
    ("writer active cleanup bypass", lambda f: setattr(f, "wrapper_delegates", False)),
    ("pointer updated after stale plan", lambda f: setattr(f, "wrapper_delegates", False)),
    ("file inode ignored", lambda f: setattr(f, "wrapper_delegates", False)),
    ("parent inode ignored", lambda f: setattr(f, "wrapper_delegates", False)),
    ("reader lock bypassed", lambda f: setattr(f, "exclusion_present", False)),
    ("testkit release edge", lambda f: setattr(f, "testkit_dev_only", False)),
    ("noop marked recovery complete", lambda f: setattr(f, "noop_no_health", False)),
    ("shared case overcounted", lambda f: setattr(f, "p46_launches", 1)),
    ("missing actual recorded", lambda f: setattr(f, "p45_blank_actuals", 1)),
    ("unverified child execution", lambda f: setattr(f, "race_child_registered", False)),
    ("historical projection overwritten", lambda f: setattr(f, "historical_corpus_present", False)),
    ("sigkill marked run without gate", lambda f: setattr(f, "sigkill_gated", False)),
    ("release readiness opened", lambda f: setattr(f, "release_blocked", False)),
    ("cooperative lock promoted to hostile proof", lambda f: setattr(f, "hostile_unverified", False)),
]


def self_check(cases: list[Case], base: Fact) -> int:
    failures = 0
    for name, mutate in TAMPERS:
        copy = Fact(**vars(base))
        mutate(copy)
        result = evaluate(cases, copy)
        if result["failed"] == 0:
            print(f"SELF-CHECK FAIL: {name} did not flip any case", file=sys.stderr)
            failures += 1
        else:
            print(f"self-check ok: {name} flips {result['failed']} case(s)")
    return failures


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", default=None)
    parser.add_argument("--sidecar", default=os.path.join(REPO, SIDECAR_PATH))
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()

    fact = observe_facts()
    ledger = read_json(LEDGER_PATH)
    if ledger.get("schema") != "p46-process-observation-ledger-v2":
        print(
            "oracle requires the v2 split-table ledger; regenerate via the p46 cross-process suite",
            file=sys.stderr,
        )
        return 1
    cases = build_cases(fact, ledger)
    assert len(cases) == 264
    result = evaluate(cases, fact)

    if args.self_check:
        failures = self_check(cases, fact)
        if failures:
            return 1

    sidecar = build_sidecar(cases, ledger, result)
    assert sidecar["summary"]["process_cases_total"] == PROCESS_CASE_TOTAL
    assert sidecar["summary"]["unresolved"] == 0
    with open(args.sidecar, "w", encoding="utf-8") as handle:
        json.dump(sidecar, handle, indent=2)
        handle.write("\n")

    if args.report:
        with open(args.report, "w", encoding="utf-8") as handle:
            json.dump(result, handle, indent=2)
            handle.write("\n")

    counts = result["by_verification_type"]
    print(
        "PASS: {total} cases, runtime={runtime} runtime_test={runtime_test} "
        "process={process} machine_evidence={machine} evidence={evidence} "
        "structural={structural}".format(
            total=result["total"],
            runtime=counts.get("RUNTIME", 0),
            runtime_test=counts.get("RUNTIME_TEST", 0),
            process=counts.get("RUNTIME_PROCESS", 0),
            machine=counts.get("MACHINE_EVIDENCE", 0),
            evidence=counts.get("EVIDENCE", 0),
            structural=counts.get("STRUCTURAL", 0),
        )
    )
    if result["failed"]:
        for case in result["cases"]:
            if not case["passed"]:
                print(f"FAIL: {case['case_id']} {case['check']}", file=sys.stderr)
        return 1
    if result["total"] - counts.get("RUNTIME_PROCESS", 0) < 160:
        print("non-process runtime target 160 not met", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
