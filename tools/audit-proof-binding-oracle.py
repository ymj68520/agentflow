#!/usr/bin/env python3
"""Independent Authority Proof Binding oracle (P20).

Generates expected verdicts for the P20 proof/witness/gate model without
reading or invoking the Rust implementation. The Rust runner recomputes
each case with its own code and compares against these expectations.

Experiments (P20 task §15.1):
  A  Authority Proof (action/run/epoch/scope/intent/revision/fence binding)
  B  Commit Witness (stream/seq/digest/action/intent and commit status)
  C  Action Start Gate (dual proof, policy, fence, test/production split)
  D  Crash / UNKNOWN (ACK loss, redelivery, takeover, reconciliation)
  E  Evidence Context (P8/P9 real-type matrix rules)
  F  Trusted Head (self-check vs independent reference vs commit witness)
  G  Hold / Incident (operation binding, correction, cause identity)
  H  Governance (frozen vocabulary, blocked production claims)

Scope: stdlib only; unregistered draft area; every case
freeze_eligibility=BLOCKED.

Run from the repository root:
    python tools/audit-proof-binding-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-audit-proof-binding"
    / "audit-proof-binding-oracle.json"
)

GENERATOR = "tools/audit-proof-binding-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
    """One independent oracle case with the P20 §15.2 provenance envelope."""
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
            "verdicts derived from v6 §24.20 authority boundaries and the "
            "P20 four-invariant proof-binding rules; never copied from Rust "
            "output or digests"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


def rows(experiment, case_type, source, data):
    return [
        case(case_id, experiment, case_type, title, source, check, code)
        for case_id, check, code, title in data
    ]


# --- Experiment A: authority proof -------------------------------------------

def experiment_a():
    data = [
        ("AUTH-01", "valid_issuance", "",
         "trusted issuer binds all dimensions and reaches ACTION_AUTHORIZATION_VERIFIED"),
        ("AUTH-02", "unknown_object", "PBV-001",
         "no registered authority object backs the proof"),
        ("AUTH-03", "cross_action", "PBV-003",
         "proof for action A cannot authorize action B"),
        ("AUTH-04", "cross_run", "PBV-004",
         "proof cannot cross run boundaries"),
        ("AUTH-05", "cross_epoch", "PBV-004",
         "proof cannot cross execution-epoch boundaries"),
        ("AUTH-06", "cross_scope", "PBV-005",
         "READ-scoped proof cannot authorize WRITE scope"),
        ("AUTH-07", "different_intent", "PBV-005",
         "proof cannot serve a different exact-intent digest"),
        ("AUTH-08", "stale_revision", "PBV-006",
         "authority revision moved after proof issuance"),
        ("AUTH-09", "stale_fence", "PBV-007",
         "owner generation fence moved after proof issuance"),
        ("AUTH-10", "revoked_authority", "PBV-006",
         "revoked authority objects cannot back a proof"),
        ("AUTH-11", "proof_no_grant_minting", "PBV-002",
         "a proof only attests evidence; it cannot mint grant authority"),
        ("AUTH-12", "single_use_registry", "PBV-003",
         "a proof consumed by action A cannot be reused for action B"),
    ]
    return rows("A", "authority-proof", "P20 task §3/§4 binding rules", data)


# --- Experiment B: commit witness --------------------------------------------

def experiment_b():
    data = [
        ("WIT-01", "available_not_commit", "PBV-011",
         "recorder availability is not a completed commit"),
        ("WIT-02", "staged_not_committed", "PBV-011",
         "an append accepted but still staged cannot gate an action"),
        ("WIT-03", "model_not_durable", "PBV-012",
         "an in-model commit is not production durable storage ACK"),
        ("WIT-04", "production_constructor_blocked", "PBV-013",
         "the production durable witness constructor is unreachable"),
        ("WIT-05", "happy_witness", "",
         "a witness matching its fact, record and action verifies in test"),
        ("WIT-06", "wrong_stream", "PBV-009",
         "a witness cannot verify against a different stream"),
        ("WIT-07", "unknown_generation", "PBV-009",
         "a witness with no queryable commit fact is rejected"),
        ("WIT-08", "production_gate", "PBV-013",
         "a test-only witness cannot pass the production environment gate"),
        ("WIT-09", "wrong_action", "PBV-010",
         "a witness bound to action A cannot serve action B"),
        ("WIT-10", "wrong_revision", "PBV-006",
         "witness authority revision differs from the current revision"),
    ]
    return rows("B", "commit-witness", "P20 task §5 commit-status layering", data)


# --- Experiment C: action start gate -----------------------------------------

def experiment_c():
    data = [
        ("GATE-01", "missing_proof", "PBV-001",
         "admission without an authority proof is blocked"),
        ("GATE-02", "missing_witness", "PBV-008",
         "pre-action-durable admission without a witness is blocked"),
        ("GATE-03", "policy_deny", "AUV-012",
         "policy denial is an authorization outcome, never an outage"),
        ("GATE-04", "recorder_down", "AUV-011",
         "recorder outage fails closed operationally"),
        ("GATE-05", "stale_authority", "PBV-006",
         "revalidation against a moved snapshot fails closed"),
        ("GATE-06", "stale_owner", "PBV-007",
         "the owner fence moved before action start"),
        ("GATE-07", "wrong_witness", "PBV-010",
         "a witness bound to another action fails the gate"),
        ("GATE-08", "unknown_state", "PBV-014",
         "an UNKNOWN action cannot be re-admitted"),
        ("GATE-09", "happy_admission", "",
         "both proofs bind the same context; one admission is counted"),
        ("GATE-10", "conflicting_redelivery", "PBV-015",
         "same action id with different intent material is rejected"),
        ("GATE-11", "production_environment", "PBV-013",
         "test witnesses cannot satisfy the production gate"),
        ("GATE-12", "primary_evidence_path", "",
         "primary-evidence-sufficient actions need no pre-action witness"),
    ]
    return rows("C", "action-gate", "P20 task §6 dual-proof gate", data)


# --- Experiment D: crash / UNKNOWN -------------------------------------------

def experiment_d():
    data = [
        ("CRASH-01", "c1_no_append", "PBV-008",
         "C1 recorder available with no append cannot start the action"),
        ("CRASH-02", "c2_staged", "PBV-011",
         "C2 append accepted without commit cannot start the action"),
        ("CRASH-03", "c3_ack_lost", "",
         "C3 commit with lost ACK redelivers idempotently, no second action"),
        ("CRASH-04", "c5_outcome_pending", "PBV-014",
         "C5 started action with pending outcome stays UNKNOWN-blocked"),
        ("CRASH-05", "c6_outcome_ack_lost", "PBV-014",
         "C6 outcome ACK loss requires reconciliation, never NOT_APPLIED"),
        ("CRASH-06", "c7_redelivery", "",
         "C7 same action id with a new delivery id reuses one track"),
        ("CRASH-07", "c8_conflicting", "PBV-015",
         "C8 same action id with different intent material is rejected"),
        ("CRASH-08", "c9_takeover", "PBV-007",
         "C9 owner takeover invalidates the old fence proof"),
        ("CRASH-09", "c11_revoked", "PBV-006",
         "C11 authority revoked between commit and start blocks the action"),
        ("CRASH-10", "c13_witness_reuse", "PBV-010",
         "C13 one witness cannot authorize a second action"),
        ("CRASH-11", "c16_reconciliation", "PBV-014",
         "C16 insufficient reconciliation evidence keeps UNKNOWN"),
    ]
    return rows("D", "crash-recovery", "P20 task §7 fault points C1-C16", data)


# --- Experiment E: evidence context ------------------------------------------

def experiment_e():
    data = [
        ("CTX-01", "matrix_completeness", "",
         "the 11-row matrix covers every inventory kind with explicit cells"),
        ("CTX-02", "run_admission_blocked", "",
         "RunAdmissionRecord keeps MISSING_PRIMARY_EVIDENCE_SOURCE"),
        ("CTX-03", "still_unknown_guard", "",
         "STILL_UNKNOWN cannot be closed without resolved evidence"),
        ("CTX-04", "real_p8_types", "",
         "matrix rows name real P8/P9 internal types, not invented strings"),
        ("CTX-05", "owner_epoch_distinct", "",
         "RunOwnerGeneration fences remain distinct from ExecutionEpoch"),
    ]
    return rows("E", "evidence-context", "P20 task §8 context matrix", data)


# --- Experiment F: trusted head ----------------------------------------------

def experiment_f():
    data = [
        ("TRUST-01", "head_not_witness", "PBV-019",
         "a chain-head reference cannot be used as an action commit witness"),
        ("TRUST-02", "stale_reference", "AHV-012",
         "an expired reference version cannot verify a new segment"),
        ("TRUST-03", "wrong_stream", "AHV-012",
         "a reference bound to another stream is rejected"),
        ("TRUST-04", "authenticated_unreachable", "AHV-013",
         "authenticated head verification has no trust root"),
        ("TRUST-05", "unpinned_claim", "AHV-013",
         "self-consistent chains cannot claim authenticated head integrity"),
    ]
    return rows("F", "trust-boundary", "P20 task §10 head/witness separation", data)


# --- Experiment G: hold / incident -------------------------------------------

def experiment_g():
    data = [
        ("HOLD-01", "place_not_release", "PBV-016",
         "a place-hold proof cannot release the hold"),
        ("HOLD-02", "hold_a_not_b", "PBV-016",
         "a proof for hold A cannot authorize hold B"),
        ("HOLD-03", "stale_hold_revision", "PBV-006",
         "a hold proof at an old revision fails revalidation"),
        ("HOLD-04", "correction_cross_stream", "PBV-017",
         "correction authority cannot be replayed on another stream"),
        ("HOLD-05", "incident_cause_identity", "",
         "cause verification matches the exact incident evidence identity"),
        ("HOLD-06", "incident_unresolved", "PBV-018",
         "an unresolved verdict cannot verify an incident cause"),
    ]
    return rows("G", "hold-incident", "P20 task §11 operation binding", data)


# --- Experiment H: governance ------------------------------------------------

def experiment_h():
    data = [
        ("GOV-01", "frozen_vocabulary", "",
         "22 events / 11 commands / 13 opcodes / 5 decisions stay frozen"),
        ("GOV-02", "inventory_integrity", "",
         "exactly one missing-source row and zero durable claims remain"),
        ("GOV-03", "p17_patch_blocked", "",
         "the P17 alignment patch stays review-only"),
        ("GOV-04", "production_durable_blocked", "PBV-013",
         "production durable commit verification stays unreachable"),
        ("GOV-05", "release_gate_closed", "",
         "the release API exposes no forged-construction path"),
        ("GOV-06", "no_registered_domain_claim", "",
         "audit hashes stay in the internal draft SHA-256 class"),
        ("GOV-07", "proof_escalation_guard", "PBV-002",
         "proofs cannot create journal facts or skip fences"),
    ]
    return rows("H", "governance", "P20 task §13/§22 maturity discipline", data)


def build_corpus():
    cases = []
    for builder in (
        experiment_a,
        experiment_b,
        experiment_c,
        experiment_d,
        experiment_e,
        experiment_f,
        experiment_g,
        experiment_h,
    ):
        cases.extend(builder())
    return {
        "schema": "agentflow.internal.audit-proof-binding-oracle/1-draft",
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "generator_implementation": GENERATOR,
        "generator_dependencies": ["python3-stdlib"],
        "case_count": len(cases),
        "cases": cases,
    }


def main():
    corpus = build_corpus()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n")
    counts = {}
    for row in corpus["cases"]:
        counts[row["experiment"]] = counts.get(row["experiment"], 0) + 1
    print(f"wrote {OUT.relative_to(ROOT)}")
    print(f"cases={corpus['case_count']} per_experiment={dict(sorted(counts.items()))}")
    blocked = all(row["freeze_eligibility"] == "BLOCKED" for row in corpus["cases"])
    print(f"freeze_eligibility_blocked={blocked}")


if __name__ == "__main__":
    main()
