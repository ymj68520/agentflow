#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P29 capability domain and
permit consumption closure gate (spec section 14, table A-J, 128 cases).

Expected codes derive solely from the P29 invariants and the PCV-001..032
vocabulary. The OCV prefix was already occupied by af-spec's oracle
validation family, so P29 registered PCV (Permit/Capability Consumption
Violation). This generator never reads Rust output, never imports
af-spec/af-audit-runtime and uses only the Python standard library. An
empty expected code means "accepted / no violation". Every case is
freeze-ineligible experimental bytes.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]

GENERATOR = "capability-domain-consumption-oracle.py"


def case(experiment, index, check, expected_code, title):
    return {
        "case_id": f"{experiment}-{index:02d}",
        "experiment": experiment,
        "title": title,
        "input": {"check": check},
        "expected": {"expected_code": expected_code},
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "expected verdicts derived from the six P29 invariants and the "
            "PCV-001..032 vocabulary; no Rust output is read"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
    }


def build_cases():
    cases = []

    # A: TEST_ONLY release reachability (14)
    a = [
        ("test_registry_constructable", "", "release dependents can build a TEST_ONLY registry"),
        ("snapshot_self_publishable", "", "callers can publish their own snapshot"),
        ("handle_issuable", "", "a current-revision handle is available"),
        ("test_permit_mintable", "", "the handle factory mints a TestOnlyHandle permit"),
        ("protected_append_reachable", "", "the ledger consumption entry is reachable end to end"),
        ("test_fact_kept_test_domain", "", "the resulting fact stays in the TEST_ONLY domain"),
        ("test_capability_elevation", "PCV-001", "test capability presented as production authority"),
        ("test_permit_outside_owner", "PCV-002", "test permit outside the model owner boundary"),
        ("registry_resolution_required", "PCV-003", "test permit without a live registry resolution"),
        ("self_declared_domain", "PCV-004", "caller-declared domain string or enum"),
        ("test_fact_masquerade", "PCV-005", "test-domain fact presented as authority-issued"),
        ("production_domain_unreachable", "PCV-006", "the production domain has no constructor"),
        ("no_feature_gated_elevation", "", "no cargo feature opens an elevation path"),
        ("general_append_unchanged", "", "general records keep the ordinary append entry"),
    ]
    for i, (check, code, title) in enumerate(a, 1):
        cases.append(case("A", i, check, code, title))

    # B: authority source / provenance (14)
    b = [
        ("foreign_registry_handle", "PCV-007", "handle from registry A resolved against B"),
        ("stale_authority_handle", "PCV-008", "superseded handle revision"),
        ("permit_provenance_unknown", "PCV-009", "permit without a provenance marker"),
        ("authority_reference_mismatch", "PCV-010", "authority reference differs at consumption"),
        ("issuer_state_owner_mismatch", "PCV-011", "permit minted outside the state owner issuer"),
        ("handle_registry_binding_missing", "PCV-012", "permit not bound to the consuming registry"),
        ("authority_issuer_path", "", "crate-internal issuers mint AuthorityIssued permits"),
        ("test_factory_provenance", "", "handle factory marks TestOnlyHandle"),
        ("clone_keeps_provenance", "", "cloning preserves the provenance marker"),
        ("current_revision_observed", "", "the context records the current revision"),
        ("snapshot_self_attestation_blocked", "", "P27 TBV-001 remains the first trusted-source gate"),
        ("tbv_freshness_retained", "", "P27 stale/foreign TBV codes stay reachable"),
        ("store_owner_boundary_separate", "", "P24 store ownership remains an independent plane"),
        ("material_binding_sealed", "", "the permit seals the exact record material fingerprint"),
    ]
    for i, (check, code, title) in enumerate(b, 1):
        cases.append(case("B", i, check, code, title))

    # C: operation-bound consumption (16)
    c = [
        ("ob01_operation_identity", "PCV-013", "same category/stream, different operation id"),
        ("operation_category_disagreement", "PCV-014", "operation enum disagrees with the category"),
        ("ob02_proof_identity", "PCV-015", "proof identity does not match the operation"),
        ("ob03_record_material", "PCV-016", "record material differs from the permit binding"),
        ("ob04_stale_revision", "PCV-017", "revision moved after permit issuance"),
        ("ob05_run_epoch", "PCV-018", "run/epoch context mismatch"),
        ("ob06_append_identity", "PCV-019", "one permit presented with another append identity"),
        ("ob07_foreign_stream_or_head", "PCV-020", "stream identity or expected head mismatch"),
        ("ob08_security_boundary", "PCV-020", "permit bound to another security boundary"),
        ("ob09_head_advanced", "PCV-025", "head advanced outside an idempotent query"),
        ("ob10_identity_material_conflict", "PCV-024", "same identity, conflicting material"),
        ("ob12_pre_action_intent", "PCV-013", "pre-action permit rebound to another action"),
        ("ob13_two_transactions", "PCV-019", "one permit reused for two transactions"),
        ("ob14_revoked_snapshot", "PCV-008", "revoked/republished snapshot makes the handle stale"),
        ("ob15_generation_owner_plane", "", "store generation stays on the P24 owner plane"),
        ("ob16_owner_takeover_revision", "PCV-017", "takeover requires the current revision"),
    ]
    for i, (check, code, title) in enumerate(c, 1):
        cases.append(case("C", i, check, code, title))

    # D: repair / correction / pre-action paths (14)
    d = [
        ("repair_happy_path", "", "ledger commit keeps the single write core"),
        ("repair_foreign_proof", "PCV-015", "foreign proof cannot drive a backfill"),
        ("repair_unified_ledger", "", "flat and coordinator entries share one ledger"),
        ("repair_identity_conflict", "", "TBV-014 identity conflict index stays in force"),
        ("repair_proof_single_use", "", "the proof index still enforces single-use"),
        ("correction_happy_path", "", "structured correction authority still succeeds"),
        ("correction_cross_seq", "PBV-017", "cross-seq correction authority is rejected"),
        ("correction_ledger_reuse", "PCV-019", "one correction permit cannot serve two identities"),
        ("pre_action_happy_path", "", "recorder permit drives the pre-action append"),
        ("pre_action_foreign_permit", "PCV-013", "foreign action id on a pre-action permit"),
        ("pre_action_counter_kept", "", "the protected action counter still moves once"),
        ("general_projection_kept", "", "primary evidence projections never require a permit"),
        ("direct_protected_append_private", "PCV-003", "the mechanical append is crate-internal"),
        ("legal_hold_unchanged", "", "legal hold authority does not regress"),
    ]
    for i, (check, code, title) in enumerate(d, 1):
        cases.append(case("D", i, check, code, title))

    # E: commit target freshness (14)
    e = [
        ("target_pins_revision", "", "the target captures the authority revision"),
        ("target_pins_transaction", "", "the target captures the transaction identity"),
        ("target_pins_head", "", "the target captures the observed head seq"),
        ("cross_transaction_reuse", "PCV-021", "target reused across transactions"),
        ("revision_moved", "PCV-022", "authority revision changed after verification"),
        ("material_changed", "PCV-023", "live record material changed after verification"),
        ("duplicate_conflict", "PCV-024", "same identity with conflicting committed material"),
        ("head_advanced_non_idempotent", "PCV-025", "head advanced and the request is not a query"),
        ("idempotent_redelivery", "", "identical redelivery returns the same fact"),
        ("historical_target_survives_append", "", "later appends do not invalidate history"),
        ("foreign_stream_target", "PCV-023", "target revalidated against a foreign stream"),
        ("missing_seq_target", "PAV-018", "target names a sequence that does not exist"),
        ("fact_domain_recorded", "", "the commit fact keeps its capability domain"),
        ("one_target_one_fact", "", "one target can never mint two conflicting facts"),
    ]
    for i, (check, code, title) in enumerate(e, 1):
        cases.append(case("E", i, check, code, title))

    # F: replay / idempotency (12)
    f = [
        ("pr01_consume_before_failure", "", "failure before consumption leaves no state"),
        ("pr02_append_failure_atomic", "", "append failure rolls back without a consumption"),
        ("pr03_commit_after_append", "", "a committed consumption is queryable"),
        ("pr04_ack_lost_query_only", "PCV-029", "ACK loss permits a query, never re-execution"),
        ("pr05_conflict_state", "PCV-024", "conflicting material is a CONFLICT verdict"),
        ("pr06_ledger_missing", "PCV-026", "replay without a queryable ledger entry"),
        ("pr07_unknown_never_not_applied", "PCV-027", "UNKNOWN is not downgraded to NOT_APPLIED"),
        ("pr08_volatile_state_lost", "PCV-028", "destroyed ledger reports VOLATILE_STATE_LOST"),
        ("pr09_stream_present_ledger_absent", "PCV-027", "record without a consumption fact stays UNKNOWN"),
        ("pr10_redelivery_same_record", "", "identical redelivery returns the same record"),
        ("pr11_outcome_unknown_distinct", "", "OUTCOME_UNKNOWN is distinct from COMMITTED_IN_MODEL"),
        ("pr12_six_verdicts_exhaustive", "", "all six recovery interpretations are represented"),
    ]
    for i, (check, code, title) in enumerate(f, 1):
        cases.append(case("F", i, check, code, title))

    # G: crash / recovery (12)
    g = [
        ("committed_in_model", "", "a recorded consumption resolves to COMMITTED_IN_MODEL"),
        ("commit_ack_unknown", "", "ACK loss resolves to COMMIT_ACK_UNKNOWN"),
        ("conflict_verdict", "", "conflicting identities resolve to CONFLICT"),
        ("recovery_required", "", "missing ledger evidence requires reconciliation"),
        ("volatile_state_lost_verdict", "", "destroyed ledgers resolve to VOLATILE_STATE_LOST"),
        ("outcome_unknown_verdict", "", "unknown identities resolve to OUTCOME_UNKNOWN"),
        ("rb_partial_commit_markers", "", "R-B partial-commit markers remain visible"),
        ("dc_outbox_not_journal", "", "the D-C outbox never becomes a second journal"),
        ("no_silent_replay", "PCV-029", "recovery never silently re-executes"),
        ("repair_recovery_view_kept", "", "the repair ledger recovery view is unchanged"),
        ("unknown_downgrade_blocked", "TBV-025", "UNKNOWN downgrade remains blocked at TBV-025"),
        ("recovery_evidence_required", "TBV-026", "empty recovery evidence remains TBV-026"),
    ]
    for i, (check, code, title) in enumerate(g, 1):
        cases.append(case("G", i, check, code, title))

    # H: security fact separation (10)
    h = [
        ("capability_provenance_plane", "", "CAPABILITY_PROVENANCE is an independent plane"),
        ("operation_verdict_plane", "", "OPERATION_BINDING_VERDICT is an independent plane"),
        ("consumption_fact_plane", "", "PERMIT_CONSUMPTION_FACT is an independent plane"),
        ("empty_capability_evidence", "PCV-027", "empty evidence reference is rejected"),
        ("issued_not_consumed", "", "issuance does not imply consumption"),
        ("consumed_not_committed", "", "a consumption fact is not a commit fact"),
        ("commit_not_witness", "PAV-021", "commit facts cannot masquerade as witnesses"),
        ("witness_not_admission", "PAV-022", "witnesses cannot masquerade as admissions"),
        ("seven_planes_retained", "", "the P27 seven planes remain unchanged"),
        ("inference_needs_evidence", "TBV-026", "cross-plane inference needs independent evidence"),
    ]
    for i, (check, code, title) in enumerate(h, 1):
        cases.append(case("H", i, check, code, title))

    # I: durable admission (12)
    i_group = [
        ("preflight_partial", "", "the admission review stays PROTOTYPE_CONTRACT_PARTIAL"),
        ("fourteen_review_items", "", "the review carries exactly fourteen items"),
        ("preflight_not_authorization", "PCV-030", "the review cannot authorize a backend"),
        ("fsync_not_authorized", "", "fsync/rename experiments remain unauthorized"),
        ("dedicated_partition_absent", "", "no dedicated test partition is approved"),
        ("admin_approval_absent", "", "no admin crash/restart approval exists"),
        ("emergency_ro_history", "", "the ext4 emergency_ro history remains evidence"),
        ("twenty_fields_retained", "", "the twenty durable field candidates remain"),
        ("fifteen_contracts_retained", "", "the fifteen contract answers remain"),
        ("twelve_resources_retained", "", "the twelve resource constraints remain"),
        ("tbv_overclaim_kept", "TBV-027", "the TBV-027 overclaim guard stays in force"),
        ("no_backend_connected", "", "no storage backend is implemented or connected"),
    ]
    for idx, (check, code, title) in enumerate(i_group, 1):
        cases.append(case("I", idx, check, code, title))

    # J: governance / compatibility (10)
    j = [
        ("frozen_vocabulary_kept", "", "healthy frozen vocabulary is accepted; tamper itself is PCV-031"),
        ("release_gate_tamper", "PCV-032", "the release gate cannot be opened without evidence"),
        ("journal_22_commands_11", "", "22 journal events and 11 commands remain"),
        ("opcodes_13_decisions_5", "", "13 opcodes and 5 decisions remain"),
        ("p17_patch_not_applied", "", "the P17 compiler alignment patch stays unapplied"),
        ("historical_corpus_unchanged", "", "P23-P28 oracle corpora stay byte-identical"),
        ("ocv_prefix_untouched", "", "the af-spec OCV family is never renumbered"),
        ("pav_tbv_retained", "", "PAV/TBV and all earlier families are retained"),
        ("governance_counts_zero", "", "ratified/closed/registered/frozen counts stay zero"),
        ("release_blocked", "", "release readiness stays RELEASE_BLOCKED"),
    ]
    for idx, (check, code, title) in enumerate(j, 1):
        cases.append(case("J", idx, check, code, title))

    return cases


def build_corpus():
    cases = build_cases()
    counts = {}
    for c in cases:
        counts[c["experiment"]] = counts.get(c["experiment"], 0) + 1
    return {
        "schema": "agentflow.internal.capability-domain-consumption/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "experiment_counts": counts,
        "case_count": len(cases),
        "vocabulary": "PCV-001..032 (OCV prefix occupied by af-spec oracle validation)",
        "cases": cases,
    }


def main():
    corpus = build_corpus()
    expected = {
        "A": 14,
        "B": 14,
        "C": 16,
        "D": 14,
        "E": 14,
        "F": 12,
        "G": 12,
        "H": 10,
        "I": 12,
        "J": 10,
    }
    assert corpus["experiment_counts"] == expected, corpus["experiment_counts"]
    assert corpus["case_count"] == 128
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in corpus["cases"])
    out = Path(
        "docs/implementation/drafts/runtime-capability-domain-consumption/"
        "capability-domain-consumption-oracle.json"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(corpus, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {out} with {len(corpus['cases'])} cases")


if __name__ == "__main__":
    main()
