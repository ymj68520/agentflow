#!/usr/bin/env python3
"""Independent Execution Security Closure oracle (P26).

Expected verdicts for mandatory commit freshness, the single transactional
repair path, canonical commitment enforcement, grant/policy commit-time
authority and recovery fact separation, derived without reading the Rust
implementation.

Experiments (P26 task section 10):
  A Execution Entry Surface (12)   B Commit Freshness (10)
  C Grant / Policy (12)            D Repair Path Closure (10)
  E Repair Crash Recovery (10)     F Canonical Commitment (10)
  G CAS / Concurrency (10)         H Recovery Fact Separation (8)
  I Backward Compatibility (8)     J Governance / Readiness (10)

Expected codes derive from the eight P26 invariants and the ECV vocabulary
in the phase document; missing machine sources return BLOCKED rather than
invented success values.

Scope: stdlib only; unregistered draft; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/execution-security-closure-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-execution-security-closure"
    / "execution-security-closure-oracle.json"
)

GENERATOR = "tools/execution-security-closure-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
    return {
        "case_id": case_id,
        "case_type": case_type,
        "experiment": experiment,
        "title": title,
        "source": source_note,
        "input": {"check": check},
        "expected": {"expected_code": expected_code},
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "verdicts derived from the eight P26 invariants and the ECV "
            "vocabulary in the phase document; framing and state transitions "
            "specified independently; never copied from Rust output"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


def rows(experiment, case_type, source, data):
    return [
        case(
            f"{experiment}-{index:02d}",
            experiment,
            case_type,
            title,
            source,
            check,
            code,
        )
        for index, (title, check, code) in enumerate(data, start=1)
    ]


# A: execution entry surface (12).
entry_cases = rows(
    "A",
    "execution-entry-surface",
    "INV-P26-01 mandatory freshness",
    [
        ("freshness-less commit rejected at the type boundary", "missing_freshness", "ECV-001"),
        ("stale authority revision at commit", "stale_authority_revision", "ECV-002"),
        ("owner fence changed after prepare", "stale_owner_fence", "ECV-003"),
        ("cas revision conflict", "cas_conflict", "ECV-004"),
        ("ledger owner changed", "ledger_owner_mismatch", "ECV-005"),
        ("conflicting redelivery material", "conflicting_redelivery", "ECV-006"),
        ("grant source missing", "grant_source_missing", "ECV-007"),
        ("grant revoked at commit", "grant_revoked", "ECV-008"),
        ("policy narrowed at commit", "policy_narrowed", "ECV-009"),
        ("missing authority machine source", "blocked_missing_source", "ECV-010"),
        ("fresh expectation with live grant succeeds", "fresh_commit", ""),
        ("entry surface has no UNVERIFIED protected writer", "inventory_complete", ""),
    ],
)

# B: commit freshness (10).
freshness_cases = rows(
    "B",
    "commit-freshness",
    "INV-P26-01 revision binding",
    [
        ("prepare proof cannot authorize alone", "prepare_not_commit", "ECV-001"),
        ("AF-01 revision advance", "af01_revision", "ECV-002"),
        ("AF-02 generation change", "af02_generation", "ECV-002"),
        ("AF-03 takeover", "af03_takeover", "ECV-003"),
        ("AF-04 ledger handoff", "af04_ledger", "ECV-005"),
        ("AF-09 cas advanced", "af09_cas", "ECV-004"),
        ("AF-11 token superseded", "af11_token", "ECV-005"),
        ("AF-12 conflicting context", "af12_conflict", "ECV-006"),
        ("guard and swap share one owner", "single_owner_commit", ""),
        ("cross-process linearization stays blocked", "linearization_blocked", ""),
    ],
)

# C: grant / policy (12).
grant_cases = rows(
    "C",
    "grant-policy-authority",
    "INV-P26-04 commit-time authority",
    [
        ("grant object lookup at commit", "grant_lookup", ""),
        ("absent grant object fails closed", "grant_absent", "ECV-007"),
        ("revoked grant observed", "grant_revoked_state", "ECV-008"),
        ("expired grant observed", "grant_expired", "ECV-009"),
        ("scope narrowed", "scope_narrowed", "ECV-009"),
        ("object revision moved", "object_revision_moved", "ECV-002"),
        ("snapshot revision mismatch", "snapshot_revision_mismatch", "ECV-010"),
        ("simulated revocation without runtime source stays blocked", "simulation_only", "ECV-010"),
        ("policy overlay narrowing verifiable", "overlay_narrowing", "ECV-009"),
        ("missing normative source blocks", "normative_source_missing", "ECV-010"),
        ("active matching grant passes", "active_grant_passes", ""),
        ("test-only snapshot cannot become a production store", "test_only_boundary", ""),
    ],
)

# D: repair path closure (10).
repair_cases = rows(
    "D",
    "repair-path-closure",
    "INV-P26-02 single transactional path",
    [
        ("flat entry delegates to the transactional core", "flat_delegation", ""),
        ("independent record_use then append unavailable", "no_independent_write", "ECV-011"),
        ("half transaction prevented by clone-and-swap", "no_half_transaction", "ECV-012"),
        ("proof reused across operations", "duplicate_proof", "ECV-013"),
        ("cross stream rejected", "cross_stream", "SAV-010"),
        ("conflicting redelivery rejected", "conflicting_redelivery", "ECV-006"),
        ("idempotent redelivery returns the record", "idempotent_redelivery", ""),
        ("head change fails before consumption", "head_change", "ECV-015"),
        ("consumed iff matching commit fact in R-A", "consumed_iff_commit", ""),
        ("R-B partial commit stays explicitly marked", "rb_partial", "ECV-022"),
    ],
)

# E: repair crash recovery (10).
repair_recovery_cases = rows(
    "E",
    "repair-crash-recovery",
    "INV-P26-05 explicit recovery evidence",
    [
        ("crash before consumption leaves clean state", "crash_before_consumption", ""),
        ("append ack lost is queried not re-appended", "ack_lost_query", "ECV-014"),
        ("ledger ack unknown stays blocked", "ledger_ack_unknown", "ECV-015"),
        ("proof revoked after issuance", "revoked_after_issuance", "ECV-015"),
        ("missing ledger at recovery", "missing_ledger", "ECV-015"),
        ("missing trusted stream at recovery", "missing_stream", "ECV-015"),
        ("one side committed other unknown", "partial_owner", "ECV-022"),
        ("volatile loss reported honestly", "volatile_loss", ""),
        ("unknown id is not not-applied", "unknown_id", "ECV-020"),
        ("conflicting material never auto-retried", "no_auto_retry", "ECV-021"),
    ],
)

# F: canonical commitment (10).
commitment_cases = rows(
    "F",
    "canonical-commitment",
    "INV-P26-03 producer/parser closure",
    [
        ("illegal raw identity rejected", "illegal_identity", "ECV-016"),
        ("non-canonical record cannot reach a witness", "witness_noncanonical", "ECV-019"),
        ("legacy truncated key blocked", "legacy_authorization", "ECV-017"),
        ("unknown version rejected", "unknown_version", "ECV-018"),
        ("canonical identity round trip", "canonical_roundtrip", ""),
        ("interior colons legal and parseable", "interior_colons", ""),
        ("256 byte boundary accepted", "boundary_256", ""),
        ("257 byte identity rejected", "boundary_257", "ECV-016"),
        ("string builder retained for reads only", "string_read_only", ""),
        ("witness parser gate enforces single domain", "single_domain", ""),
    ],
)

# G: CAS / concurrency (10).
cas_cases = rows(
    "G",
    "cas-concurrency",
    "deterministic single-winner commit",
    [
        ("two writers one winner", "single_winner", "ECV-004"),
        ("stale writer fails closed", "stale_writer", "ECV-003"),
        ("conflicting intent rejected", "conflicting_intent", "ECV-006"),
        ("duplicate transaction idempotent", "duplicate_idempotent", ""),
        ("commit failure leaves zero consumption", "zero_partial_consumption", ""),
        ("fence revalidated at commit", "fence_revalidation", "ECV-003"),
        ("generation revalidated at commit", "generation_revalidation", "ECV-002"),
        ("no sleep based scheduling", "deterministic_faults", ""),
        ("proof consumption state checked", "proof_consumption_check", ""),
        ("unknown state blocks re-admission", "unknown_readmission", "ECV-021"),
    ],
)

# H: recovery fact separation (8).
recovery_cases = rows(
    "H",
    "recovery-fact-separation",
    "four-plane facts stay distinct",
    [
        ("audit committed distinct from admission", "audit_vs_admission", ""),
        ("missing receipt not inferred as not-executed", "no_not_applied_inference", "ECV-020"),
        ("outcome unknown distinct from invocation", "unknown_vs_invocation", ""),
        ("volatile state never durable recovery", "volatile_not_durable", "ECV-023"),
        ("reconciliation required stays explicit", "reconciliation_required", "ECV-022"),
        ("empty store cannot prove non-occurrence", "empty_store_inference", "ECV-020"),
        ("process local vs test snapshot vs production", "three_recovery_classes", ""),
        ("insufficient evidence blocks full claim", "insufficient_evidence", "ECV-022"),
    ],
)

# I: backward compatibility (8).
compat_cases = rows(
    "I",
    "backward-compatibility",
    "INV-P26-06 zero historical regression",
    [
        ("P18-P25 projections byte-pinned", "historical_projections", ""),
        ("legacy truncated key read-only", "legacy_readonly", "ECV-017"),
        ("AEV family retained", "aev_retained", ""),
        ("FTV family retained", "ftv_retained", ""),
        ("SAV family retained", "sav_retained", ""),
        ("historical oracles unchanged", "historical_oracles", ""),
        ("journal event count unchanged", "journal_vocabulary", ""),
        ("no V3 commitment introduced", "no_v3", ""),
    ],
)

# J: governance / readiness (10).
governance_cases = rows(
    "J",
    "governance-readiness",
    "release discipline",
    [
        ("ratified count zero", "ratified_zero", ""),
        ("field closed count zero", "field_closed_zero", ""),
        ("machine registered count zero", "machine_registered_zero", ""),
        ("conformance frozen count zero", "conformance_frozen_zero", ""),
        ("durable backend blocked", "durable_backend_blocked", "ECV-023"),
        ("external exactly-once unverified", "exactly_once_unverified", ""),
        ("release gate tamper rejected", "release_gate_tamper", "ECV-024"),
        ("oracle provenance required", "oracle_provenance", "ECV-024"),
        ("p17 patch stays unapplied", "p17_unapplied", ""),
        ("release readiness blocked", "release_blocked", ""),
    ],
)

all_cases = (
    entry_cases
    + freshness_cases
    + grant_cases
    + repair_cases
    + repair_recovery_cases
    + commitment_cases
    + cas_cases
    + recovery_cases
    + compat_cases
    + governance_cases
)

corpus = {
    "schema": "agentflow.internal.execution-security-closure/1-draft",
    "status_markers": [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ],
    "generator_implementation": GENERATOR,
    "generator_version": "python3-stdlib/1",
    "title": "P26 execution security closure oracle",
    "ratified": False,
    "freeze_eligibility": "BLOCKED",
    "case_count": len(all_cases),
    "experiment_counts": {
        "A": len(entry_cases),
        "B": len(freshness_cases),
        "C": len(grant_cases),
        "D": len(repair_cases),
        "E": len(repair_recovery_cases),
        "F": len(commitment_cases),
        "G": len(cas_cases),
        "H": len(recovery_cases),
        "I": len(compat_cases),
        "J": len(governance_cases),
    },
    "cases": all_cases,
}


def main():
    OUT.parent.mkdir(parents=True, exist_ok=True)
    rendered = json.dumps(corpus, indent=2, ensure_ascii=False) + "\n"
    OUT.write_text(rendered, encoding="utf-8")
    print(f"wrote {len(all_cases)} cases to {OUT}")


if __name__ == "__main__":
    main()
