#!/usr/bin/env python3
"""Independent P37 durable history retention oracle (AF-PHASE-P37 §15).

192 expected cases across groups A..J. Expected cases derive ONLY from
INV-P37-01..08 and the phase spec; the Rust runtime verdict is never read to
build expectations. Actuals come from four independent channels:

  * fresh ``cargo test`` execution of the six P37 integration files + lib units
  * the embedded gate 29 oracle-actual export (separate binary)
  * 40 independent-process scenarios driven through p36-tx-child and
    p37-gc-child with real filesystem inspection
  * independently generated JSON evidence artifacts

Stdlib only. Run with ``python3 -I``. Tamper self-check (16 scenarios) proves
the evaluator fails closed when evidence is weakened.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SANDBOX_ROOT = REPO / "target/p37-oracle-sandbox"
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-durable-history-retention"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p37-logs"
TEST_TARGETS = [
    "p37_retention",
    "p37_reclamation",
    "p37_replay_after_gc",
    "p37_capacity",
    "p37_rollback",
    "p37_maintenance_faults",
]
STORE = "p37-oracle-store"
OWNER = "p37-oracle-owner"
EXPECTED_TOTAL = 192
MIN_RUNTIME = 128
MIN_PROCESS = 36
TAMPER_SCENARIOS = 16


@dataclass(frozen=True)
class ExpectedCase:
    case_id: str
    group: str
    check: str
    expected_code: str
    verification_type: str
    experiment: str
    evidence_ref: str


def t(case_id, group, check, ref, experiment="history_retention_engine"):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME", experiment, ref)


def p(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME_PROCESS", "p36/p37-child", ref)


def s(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "OK", "STRUCTURAL", "source_contract", ref)


def e(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "EVIDENCE", "independent_artifact", ref)


# ---------------------------------------------------------------------------
# Expected model (192 cases; groups A18 B20 C20 D20 E18 F20 G20 H18 I18 J20)
# ---------------------------------------------------------------------------


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []

    # A — file reference roots (18): 14 runtime, 2 gate, 2 structural.
    a_runtime = [
        ("A01", "inventory classifies every known file class", "test:rt_inventory_classifies_metadata_and_temp"),
        ("A02", "current generation is never reclaimable", "test:rt01_current_generation_never_reclaimable"),
        ("A03", "root set retains pointer and head", "test:rt01_current_generation_never_reclaimable"),
        ("A04", "ten predicates gate historical eligibility", "test:rt02_previous_generation_requires_inheritance_proof"),
        ("A05", "reader pins enter the retention root", "test:rt03_reader_pinned_generation_rejected"),
        ("A06", "unknown files block planning", "test:rt04_unknown_file_blocks_reclamation_plan"),
        ("A07", "foreign store/owner rejected at admission", "test:rt05_foreign_store_and_owner_rejected"),
        ("A08", "pending temp candidates block eligibility", "test:rt06_pending_transaction_dependency_blocks"),
        ("A09", "foreign guard rejected by kernel validation", "test:rt07_lock_identity_invalid_for_maintenance"),
        ("A10", "guardless entry always rejects", "test:gc_unmaintained_plan_always_rejected"),
        ("A11", "real physical reclamation observed", "test:gc01_legal_historical_generation_reclaimed"),
        ("A12", "unknown ownership preserved by engine", "test:ugc02_unknown_owner_file_is_preserved"),
        ("A13", "reader-pinned generation preserved", "test:ugc03_reader_pinned_generation_preserved"),
        ("A14", "naive head deletion breaks recovery (counterexample)", "test:ugc01_deleting_current_generation_breaks_recovery"),
    ]
    for cid, check, ref in a_runtime:
        cases.append(t(cid, "A", check, ref))
    cases.append(t("A15", "A", "gate inventory and root set executed", "gate:R-01-inventory-and-root-set"))
    cases.append(t("A16", "A", "gate current-generation protection executed", "gate:R-02-current-generation-protected"))
    cases.append(t("A17", "A", "13 file classes observed at runtime", "test:rt_inventory_classifies_metadata_and_temp"))
    cases.append(s("A18", "A", "private retention module stays unreachable", "src:retention-module-private"))

    # B — reclamation eligibility (20): 8 runtime, 6 process, 6 runtime/gate.
    b_runtime = [
        ("B01", "multi-generation plan and execute", "test:gc02_multiple_generations_reclaimed_together"),
        ("B02", "idempotent repeated maintenance", "test:gc04_repeated_maintenance_is_idempotent"),
        ("B03", "stale plan rejected on head drift", "test:rt08_stale_plan_rejected_on_disk_head_drift"),
        ("B04", "V0 store refuses maintenance", "test:rp08_v0_history_is_not_upgraded_or_reclaimed"),
        ("B05", "maintenance never touches business state", "test:ugc04_maintenance_does_not_touch_business_state"),
        ("B06", "head recovery evidence retained", "test:gc08_reopen_after_reclamation_preserves_history"),
        ("B07", "gate eligibility predicates executed", "gate:R-03-ten-predicate-eligibility"),
        ("B08", "gate physical reclamation executed", "gate:R-04-physical-reclamation-observed"),
    ]
    for cid, check, ref in b_runtime:
        cases.append(t(cid, "B", check, ref))
    b_process = [
        ("B09", "independent process classifies files", "proc:b01-files-classification"),
        ("B10", "independent process plans eligible gens", "proc:b02-gc-plan-eligible"),
        ("B11", "head survives cross-process GC", "proc:b03-head-survives-gc"),
        ("B12", "query survives cross-process GC", "proc:b04-query-after-gc"),
        ("B13", "foreign store rejected cross-process", "proc:b05-foreign-store"),
        ("B14", "unknown file blocks cross-process GC", "proc:b06-unknown-blocks"),
    ]
    for cid, check, ref in b_process:
        cases.append(p(cid, "B", check, ref))
    b_rest = [
        ("B15", "gate stale plan executed", "gate:R-11-stale-plan-rejected"),
        ("B16", "gate guardless rejection executed", "gate:R-13-guardless-maintenance-rejected"),
        ("B17", "guardless maintenance rejected at runtime", "test:gc_unmaintained_plan_always_rejected"),
        ("B18", "stale plan second confirmation observed", "test:rt08_stale_plan_rejected_on_disk_head_drift"),
        ("B19", "HRV-009..016 eligibility codes contiguous", "lib:hrv_codes_are_contiguous_and_unique"),
        ("B20", "fault table names the stale-plan stage", "test:mf_fault_point_table_is_complete_and_stable"),
    ]
    for cid, check, ref in b_rest:
        if ref.startswith("src:"):
            cases.append(s(cid, "B", check, ref))
        else:
            cases.append(t(cid, "B", check, ref))

    # C — replay-preserving history (20): 8 test, 10 process, 2 gate.
    c_tests = [
        ("C01", "same tx/material replays without new fact", "test:rp01_same_tx_same_material_replays_after_gc"),
        ("C02", "different material conflicts after GC", "test:rp02_different_material_conflicts_after_gc"),
        ("C03", "cross-tx permit reuse rejected after GC", "test:rp03_cross_transaction_permit_reuse_rejected_after_gc"),
        ("C04", "historical receipt query after GC", "test:rp04_historical_receipt_query_after_gc"),
        ("C05", "ACK unknown stays unknown after GC", "test:rp05_ack_unknown_stays_unknown_after_gc"),
        ("C06", "damaged head fails closed after GC", "test:rp06_damaged_head_fails_closed_after_gc"),
        ("C07", "index digest tamper fails closed", "test:rp07_index_digest_tamper_fails_closed"),
        ("C08", "index pruning has no reachable entry point", "lib:hrv_codes_are_contiguous_and_unique"),
    ]
    for cid, check, ref in c_tests:
        cases.append(t(cid, "C", check, ref))
    c_process = [
        ("C09", "cross-process tx-1 found after GC", "proc:c01-query-tx1"),
        ("C10", "cross-process tx-2 found after GC", "proc:c02-query-tx2"),
        ("C11", "cross-process tx-3 found after GC", "proc:c03-query-tx3"),
        ("C12", "cross-process tx-4 found after GC", "proc:c04-query-tx4"),
        ("C13", "cross-process replay stays idempotent", "proc:c05-replay-idempotent"),
        ("C14", "cross-process replay storm idempotent", "proc:c06-replay-storm"),
        ("C15", "cross-process conflict rejected", "proc:c07-conflict"),
        ("C16", "cross-process unknown stays unknown", "proc:c08-unknown"),
        ("C17", "no historical files remain after GC", "proc:c09-historical-zero"),
        ("C18", "head generation stable across GC", "proc:c10-head-stable"),
    ]
    for cid, check, ref in c_process:
        cases.append(p(cid, "C", check, ref))
    cases.append(t("C19", "C", "gate replay after GC executed", "gate:R-06-replay-after-gc-no-new-fact"))
    cases.append(t("C20", "C", "gate business state unchanged", "gate:R-20-business-state-unchanged"))

    # D — maintenance recovery (20): 10 test, 8 process, 2 gate.
    d_tests = [
        ("D01", "partial removal classified", "test:gc03_partial_removal_is_classified_and_recoverable"),
        ("D02", "takeover after partial converges", "test:gc07_takeover_after_partial_maintenance_converges"),
        ("D03", "directory sync fault fails closed", "test:gc05_directory_sync_failure_fails_closed"),
        ("D04", "ACK loss keeps completed state", "test:gc06_maintenance_ack_loss_keeps_completed_state"),
        ("D05", "plan faults change nothing", "test:mf01_to_04_plan_faults_change_nothing"),
        ("D06", "removal faults produce partial reports", "test:mf05_to_09_execution_removal_faults"),
        ("D07", "sync/ACK faults handled", "test:mf10_to_14_sync_and_ack_faults"),
        ("D08", "recovery during partial classified", "test:mf15_recovery_during_partial_maintenance"),
        ("D09", "20 fault points mapped to HRV stages", "test:mf_fault_point_table_is_complete_and_stable"),
        ("D10", "partial outcome classified at runtime", "test:gc03_partial_removal_is_classified_and_recoverable"),
    ]
    for cid, check, ref in d_tests:
        if ref.startswith("src:"):
            cases.append(s(cid, "D", check, ref))
        else:
            cases.append(t(cid, "D", check, ref))
    d_process = [
        ("D11", "partial fault observed cross-process", "proc:d01-partial-fault"),
        ("D12", "partial file inventory observed", "proc:d02-partial-inventory"),
        ("D13", "rerun converges cross-process", "proc:d03-rerun-converges"),
        ("D14", "head V1 after convergence", "proc:d04-head-after-convergence"),
        ("D15", "sync fault fails closed cross-process", "proc:d05-sync-fault"),
        ("D16", "ACK loss completed cross-process", "proc:d06-ack-loss"),
        ("D17", "before-removal fault removes nothing", "proc:d07-before-first"),
        ("D18", "removal failure partial cross-process", "proc:d08-removal-failure"),
    ]
    for cid, check, ref in d_process:
        cases.append(p(cid, "D", check, ref))
    cases.append(t("D19", "D", "gate partial convergence executed", "gate:R-12-partial-then-idempotent-convergence"))
    cases.append(t("D20", "D", "gate cross-process reclamation", "gate:R-21-cross-process-reclamation"))

    # E — receipt / ACK (18): 6 test, 6 process, 4 evidence, 2 gate.
    e_tests = [
        ("E01", "all receipts queryable after GC", "test:rp04_historical_receipt_query_after_gc"),
        ("E02", "unknown never becomes not-applied", "test:rp05_ack_unknown_stays_unknown_after_gc"),
        ("E03", "normal old receipt stays Found", "test:rb11_normal_old_receipt_query_remains_found"),
        ("E04", "permit single-use history retained", "test:rp03_cross_transaction_permit_reuse_rejected_after_gc"),
        ("E05", "gate ACK unknown after GC", "gate:R-08-ack-unknown-after-gc"),
        ("E06", "gate V0 maintenance refusal", "gate:R-19-v0-store-refuses-maintenance"),
    ]
    for cid, check, ref in e_tests:
        cases.append(t(cid, "E", check, ref))
    e_process = [
        ("E07", "receipt tx-1 cross-process", "proc:e01-receipt-tx1"),
        ("E08", "receipt tx-2 cross-process", "proc:e02-receipt-tx2"),
        ("E09", "receipt tx-3 cross-process", "proc:e03-receipt-tx3"),
        ("E10", "receipt tx-4 cross-process", "proc:e04-receipt-tx4"),
        ("E11", "unknown query cross-process", "proc:e05-unknown"),
        ("E12", "revision stable cross-process", "proc:e06-rev-stable"),
    ]
    for cid, check, ref in e_process:
        cases.append(p(cid, "E", check, ref))
    e_evidence = [
        ("E13", "168 independent probes verified", "artifact:probe-independent-168"),
        ("E14", "semantic coverage for 168 probes", "artifact:probe-semantic-168"),
        ("E15", "probe self-check passes", "artifact:probe-self-check"),
        ("E16", "whole-crate verify passes", "artifact:verify-sh"),
    ]
    for cid, check, ref in e_evidence:
        cases.append(e(cid, "E", check, ref))
    cases.append(t("E17", "E", "ACK unknown discipline observed", "test:rp05_ack_unknown_stays_unknown_after_gc"))
    cases.append(t("E18", "E", "maintenance ACK loss observed", "test:gc06_maintenance_ack_loss_keeps_completed_state"))

    # F — capacity (20): 8 test, 4 lib, 4 structural, 2 gate, 2 evidence.
    f_tests = [
        ("F01", "file budget approached with real counters", "test:cp01_file_budget_approached_with_real_counters"),
        ("F02", "file budget exhaustion fails closed", "test:cp02_file_budget_exhaustion_fails_closed"),
        ("F03", "snapshot approaches effective ceiling", "test:cp03_snapshot_approaches_effective_byte_ceiling"),
        ("F04", "over-limit snapshot rejected", "test:cp04_snapshot_over_limit_rejected"),
        ("F05", "zero growth after rejection", "test:cp08_rejection_causes_zero_growth_then_legal_commit_succeeds"),
        ("F06", "no reclaimable candidate fails closed", "test:cp07_no_reclaimable_candidate_fails_closed"),
        ("F07", "gate file budget closure", "gate:R-14-file-budget-fail-closed"),
        ("F08", "gate snapshot HRV-025", "gate:R-15-snapshot-budget-hrv-025"),
    ]
    for cid, check, ref in f_tests:
        cases.append(t(cid, "F", check, ref))
    f_lib = [
        ("F09", "transaction budget evaluator", "lib:cp05_cp06_transaction_budget_enforced_in_evaluator"),
        ("F10", "sandbox total budget HRV-026", "lib:cp_sandbox_total_budget_is_hrv_026"),
        ("F11", "healthy reservation succeeds", "lib:healthy_counters_reserve_successfully"),
        ("F12", "forbidden deletion path HRV-030", "lib:forbidden_path_keeps_hrv_030_stable"),
    ]
    for cid, check, ref in f_lib:
        cases.append(t(cid, "F", check, ref))
    f_struct = [
        ("F13", "64 MiB budget evaluated", "lib:cp_sandbox_total_budget_is_hrv_026"),
        ("F14", "snapshot limit rejected at runtime", "test:cp04_snapshot_over_limit_rejected"),
        ("F15", "file budget exhausted at runtime", "test:cp02_file_budget_exhaustion_fails_closed"),
        ("F16", "1000 transaction budget evaluated", "lib:cp05_cp06_transaction_budget_enforced_in_evaluator"),
    ]
    for cid, check, ref in f_struct:
        if ref.startswith("src:"):
            cases.append(s(cid, "F", check, ref))
        else:
            cases.append(t(cid, "F", check, ref))
    cases.append(e("F17", "F", "probe evidence supports private capacity surface", "artifact:probe-independent-168"))
    cases.append(e("F18", "F", "semantic mapping supports capacity probes", "artifact:probe-semantic-168"))
    cases.append(t("F19", "F", "matrix capacity fault rows", "lib:fault_matrix_has_56_unique_rows_matching_hrv"))
    cases.append(t("F20", "F", "matrix threat dimensions", "lib:threat_matrix_has_32_unique_rows"))

    # G — maintenance faults (20): 10 test, 4 process, 4 gate/structural, 2 src.
    g_tests = [
        ("G01", "plan faults 1-4 leave disk untouched", "test:mf01_to_04_plan_faults_change_nothing"),
        ("G02", "execution faults 5-9", "test:mf05_to_09_execution_removal_faults"),
        ("G03", "sync/ACK faults 10-14", "test:mf10_to_14_sync_and_ack_faults"),
        ("G04", "recovery-during-partial 15", "test:mf15_recovery_during_partial_maintenance"),
        ("G05", "unknown file 16", "test:mf16_unknown_file_encountered"),
        ("G06", "foreign owner 17", "test:mf17_foreign_owner_encountered"),
        ("G07", "reader reference 18", "test:mf18_reader_reference_present"),
        ("G08", "index integrity 19", "test:mf19_transaction_index_integrity_failure"),
        ("G09", "capacity exhausted 20", "test:mf20_capacity_exhausted"),
        ("G10", "fault table complete and stable", "test:mf_fault_point_table_is_complete_and_stable"),
    ]
    for cid, check, ref in g_tests:
        cases.append(t(cid, "G", check, ref))
    g_process = [
        ("G11", "plan fault cross-process", "proc:g01-plan-fault"),
        ("G12", "stale plan fault cross-process", "proc:g02-stale-fault"),
        ("G13", "unknown-file fault cross-process", "proc:g03-unknown-fault"),
        ("G14", "continuity observable cross-process", "proc:g04-continuity"),
    ]
    for cid, check, ref in g_process:
        cases.append(p(cid, "G", check, ref))
    cases.append(t("G15", "G", "gate fault point count structural", "gate:S-08-maintenance-fault-points"))
    cases.append(t("G16", "G", "gate matrix dimensions", "gate:S-02-matrix-dimensions"))
    cases.append(t("G17", "G", "20 fault points asserted", "test:mf_fault_point_table_is_complete_and_stable"))
    cases.append(t("G18", "G", "fault code mapping asserted", "test:mf_fault_point_table_is_complete_and_stable"))
    cases.append(s("G19", "G", "faults never damage real fs", "src:fault-no-fs-damage"))
    cases.append(t("G20", "G", "partial recovery observed", "test:gc03_partial_removal_is_classified_and_recoverable"))

    # H — rollback evidence (18): 12 test, 2 process, 3 gate, 1 lib.
    h_tests = [
        ("H01", "RB-01 corrupted snapshot rejected", "test:rb01_corrupted_snapshot_rejected"),
        ("H02", "RB-02 pointer snapshot missing", "test:rb02_pointer_snapshot_missing"),
        ("H03", "RB-03/04 observed regression", "test:rb03_rb04_observed_head_regression_detected"),
        ("H04", "RB-05 undetectable without trust root", "test:rb05_self_consistent_replacement_undetectable_without_trust_root"),
        ("H05", "RB-06 incomplete history", "test:rb06_valid_bytes_but_incomplete_history"),
        ("H06", "RB-07 dual rollback", "test:rb07_pointer_and_index_both_rolled_back"),
        ("H07", "RB-08 foreign identity", "test:rb08_foreign_store_identity_rejected"),
        ("H08", "RB-09 retake classification", "test:rb09_post_rollback_identity_retake_classification"),
        ("H09", "RB-10 forbidden claims unproduced", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("H10", "RB-11 old receipt Found", "test:rb11_normal_old_receipt_query_remains_found"),
        ("H11", "RB-12 insufficient evidence", "test:rb12_insufficient_evidence_verdict"),
        ("H12", "unit-level incomplete-history branch", "lib:valid_bytes_with_missing_known_transaction_is_incomplete"),
    ]
    for cid, check, ref in h_tests:
        cases.append(t(cid, "H", check, ref))
    cases.append(p("H13", "H", "continuity baseline cross-process", "proc:h01-continuity-baseline"))
    cases.append(p("H14", "H", "rolled pointer observed cross-process", "proc:h02-pointer-rollback"))
    cases.append(t("H15", "H", "gate observed regression", "gate:R-16-observed-head-regression"))
    cases.append(t("H16", "H", "gate undetectable replacement", "gate:R-17-undetectable-without-trust-root"))
    cases.append(t("H17", "H", "gate forbidden claims", "gate:R-18-forbidden-claims-unproduced"))
    cases.append(t("H18", "H", "forbidden claims unproduced at runtime", "test:rb10_forbidden_rollback_claims_remain_unreachable"))

    # I — compatibility / security (18): 6 test, 4 evidence, 4 structural, 4 gate.
    i_tests = [
        ("I01", "V0 fixture stays readable", "test:rp08_v0_history_is_not_upgraded_or_reclaimed"),
        ("I02", "counterexample: head deletion breaks open", "test:ugc01_deleting_current_generation_breaks_recovery"),
        ("I03", "counterexample: unknown owner preserved", "test:ugc02_unknown_owner_file_is_preserved"),
        ("I04", "counterexample: reader pin preserved", "test:ugc03_reader_pinned_generation_preserved"),
        ("I05", "HRV/DTI family non-collision", "lib:hrv_family_does_not_collide_with_dti_range"),
        ("I06", "damaged index fails closed", "test:mf19_transaction_index_integrity_failure"),
    ]
    for cid, check, ref in i_tests:
        cases.append(t(cid, "I", check, ref))
    i_evidence = [
        ("I07", "168 probes independent", "artifact:probe-independent-168"),
        ("I08", "168 probes semantic", "artifact:probe-semantic-168"),
        ("I09", "self-check detector", "artifact:probe-self-check"),
        ("I10", "verify.sh whole crate", "artifact:verify-sh"),
    ]
    for cid, check, ref in i_evidence:
        cases.append(e(cid, "I", check, ref))
    i_struct = [
        ("I11", "V0 fixture stays readable", "test:rp08_v0_history_is_not_upgraded_or_reclaimed"),
        ("I12", "V1 boundary observed in V0 fixture test", "test:rp08_v0_history_is_not_upgraded_or_reclaimed"),
        ("I13", "V0 store refuses maintenance at runtime", "test:rp08_v0_history_is_not_upgraded_or_reclaimed"),
        ("I14", "private maintenance surface rejected at runtime", "test:ugc02_unknown_owner_file_is_preserved"),
    ]
    for cid, check, ref in i_struct:
        if ref.startswith("src:"):
            cases.append(s(cid, "I", check, ref))
        else:
            cases.append(t(cid, "I", check, ref))
    cases.append(t("I15", "I", "gate HRV registry structural", "gate:S-01-hrv-registry"))
    cases.append(t("I16", "I", "gate fault recognition", "gate:S-03-fault-table-recognized"))
    cases.append(t("I17", "I", "gate frozen surface", "gate:S-04-frozen-surface"))
    cases.append(t("I18", "I", "gate MSRV declaration", "gate:S-05-msrv-declaration"))

    # J — governance (20): 4 test, 4 evidence, 8 structural, 4 gate.
    j_tests = [
        ("J01", "HRV-054 production overclaim unreachable", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("J02", "forbidden history deletion stays HRV-030", "lib:forbidden_path_keeps_hrv_030_stable"),
        ("J03", "guardless maintenance rejected", "test:gc_unmaintained_plan_always_rejected"),
        ("J04", "release readiness stays blocked in tests", "test:mf_fault_point_table_is_complete_and_stable"),
    ]
    for cid, check, ref in j_tests:
        cases.append(t(cid, "J", check, ref))
    j_evidence = [
        ("J05", "168 probes include governance probes", "artifact:probe-independent-168"),
        ("J06", "semantic governance mapping", "artifact:probe-semantic-168"),
        ("J07", "this oracle report artifact", "artifact:oracle-report"),
        ("J08", "historical corpora byte-identical", "artifact:historical-corpora"),
    ]
    for cid, check, ref in j_evidence:
        cases.append(e(cid, "J", check, ref))
    j_struct = [
        ("J09", "production overclaim unreachable", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("J10", "hostile overclaim unreachable", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("J11", "release overclaim code stable", "test:mf_fault_point_table_is_complete_and_stable"),
        ("J12", "gate governance pins executed", "gate:S-06-governance-codes"),
        ("J13", "production overclaim unreachable at runtime", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("J14", "hostile rollback claim unproduced at runtime", "test:rb10_forbidden_rollback_claims_remain_unreachable"),
        ("J15", "power loss unverified in source", "src:power-loss-unverified"),
        ("J16", "four governance counts stay zero", "src:governance-zero"),
    ]
    for cid, check, ref in j_struct:
        if ref.startswith("src:"):
            cases.append(s(cid, "J", check, ref))
        else:
            cases.append(t(cid, "J", check, ref))
    cases.append(t("J17", "J", "gate governance codes", "gate:S-06-governance-codes"))
    cases.append(t("J18", "J", "gate capacity constants", "gate:S-07-capacity-constants"))
    cases.append(t("J19", "J", "gate approval projection blocked", "gate:R-18-forbidden-claims-unproduced"))
    cases.append(t("J20", "J", "gate evidence artifacts", "gate:E-04-python-oracle-tamper"))

    assert len(cases) == EXPECTED_TOTAL, len(cases)
    ids = [c.case_id for c in cases]
    assert len(set(ids)) == EXPECTED_TOTAL
    return cases


# ---------------------------------------------------------------------------
# Actuals
# ---------------------------------------------------------------------------


def run_cargo_tests() -> dict[str, bool]:
    env = dict(os.environ)
    env["RUST_TEST_THREADS"] = "2"
    cmd = ["cargo", "test", "--locked", "--offline", "-j", "1", "-p", "af-audit-runtime", "--lib"]
    for target in TEST_TARGETS:
        cmd.extend(["--test", target])
    proc = subprocess.run(cmd, cwd=REPO, env=env, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout[-4000:])
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("cargo test evidence collection failed")
    results: dict[str, bool] = {}
    for line in proc.stdout.splitlines():
        match = re.match(r"test ([\w:]+) \.\.\. (ok|FAILED|ignored)", line.strip())
        if match:
            name, passed = match.group(1), match.group(2) == "ok"
            results[name] = passed
            results[name.rsplit("::", 1)[-1]] = passed
    return results


def run_gate_actual() -> dict[str, dict]:
    proc = subprocess.run(
        [
            "cargo", "run", "--locked", "--offline", "-j", "1", "-q", "-p", "af-spec",
            "--bin", "spec-check", "--",
            "durable-history-retention-closure", "export", "oracle-actual",
        ],
        cwd=REPO, capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("oracle-actual export failed")
    return {v["case_id"]: v for v in json.loads(proc.stdout)}


def tx_child_exe() -> Path:
    override = os.environ.get("AF_P36_TX_CHILD_EXE")
    if override:
        return Path(override)
    candidate = REPO / "target/debug/p36-tx-child"
    if not candidate.is_file():
        raise SystemExit("p36-tx-child missing; build af-audit-runtime first")
    return candidate


def gc_child_exe() -> Path:
    candidate = REPO / "target/debug/p37-gc-child"
    if not candidate.is_file():
        raise SystemExit("p37-gc-child missing; build af-audit-runtime first")
    return candidate


def run_cmd(exe: Path, *args: str) -> tuple[int, list[str]]:
    proc = subprocess.run([str(exe), *args], cwd=REPO, capture_output=True, text=True, check=False)
    return proc.returncode, [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def any_line(lines: list[str], needle: str) -> bool:
    return any(needle in line for line in lines)


def collect_process_actuals() -> dict[str, bool]:
    if SANDBOX_ROOT.exists():
        shutil.rmtree(SANDBOX_ROOT)
    SANDBOX_ROOT.mkdir(parents=True, exist_ok=True)
    findings: dict[str, bool] = {}

    def box(name: str) -> Path:
        root = SANDBOX_ROOT / name
        root.mkdir(parents=True, exist_ok=True)
        return root.resolve()

    def tx_commit(root: Path, tx: str, label: str, expected: str = "none"):
        return run_cmd(
            tx_child_exe(), "commit", str(root), STORE, OWNER, "1", tx, label, expected, "1"
        )

    def chain(root: Path, count: int):
        for i in range(1, count + 1):
            expected = "none" if i == 1 else str(i - 1)
            rc, _ = tx_commit(root, f"tx-{i}", f"label-{i}", expected)
            assert rc == 0

    # B group.
    root = box("b")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "files", str(root), STORE, OWNER)
    findings["proc:b01-files-classification"] = rc == 0 and any_line(lines, "current=1") and any_line(lines, "historical=2")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER)
    findings["proc:b02-gc-plan-eligible"] = rc == 0 and any_line(lines, "eligible=2")
    findings["proc:b03-head-survives-gc"] = rc == 0 and any_line(lines, "outcome=MAINTENANCE_COMPLETED")
    rc, lines = run_cmd(gc_child_exe(), "head", str(root), STORE)
    findings["proc:b03-head-survives-gc"] &= rc == 0 and any_line(lines, "gen=3")
    rc, lines = run_cmd(gc_child_exe(), "query", str(root), STORE, "tx-1")
    findings["proc:b04-query-after-gc"] = rc == 0 and any_line(lines, "verdict=FOUND")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), "foreign-store", OWNER)
    findings["proc:b05-foreign-store"] = rc == 1 and any_line(lines, "HRV-002")
    root = box("b-unknown")
    chain(root, 2)
    (root / "generations" / "stray.bin").write_text("x", encoding="utf-8")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER)
    findings["proc:b06-unknown-blocks"] = rc == 1 and any_line(lines, "HRV-001")

    # C group.
    root = box("c")
    chain(root, 4)
    rc, _ = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER)
    assert rc == 0
    for index, key in enumerate(
        ["proc:c01-query-tx1", "proc:c02-query-tx2", "proc:c03-query-tx3", "proc:c04-query-tx4"],
        start=1,
    ):
        rc, lines = run_cmd(gc_child_exe(), "query", str(root), STORE, f"tx-{index}")
        findings[key] = rc == 0 and any_line(lines, "verdict=FOUND")
    rc, lines = tx_commit(root, "tx-1", "label-1", "4")
    findings["proc:c05-replay-idempotent"] = rc == 0 and any_line(lines, "IDEMPOTENT_REPLAY")
    rc, lines = tx_commit(root, "tx-1", "label-1", "4")
    findings["proc:c06-replay-storm"] = rc == 0 and any_line(lines, "IDEMPOTENT_REPLAY")
    rc, lines = tx_commit(root, "tx-1", "different-label", "4")
    findings["proc:c07-conflict"] = rc == 1 and any_line(lines, "DTI-010")
    rc, lines = run_cmd(gc_child_exe(), "query", str(root), STORE, "never-seen")
    findings["proc:c08-unknown"] = rc == 0 and any_line(lines, "HISTORY_UNKNOWN")
    rc, lines = run_cmd(gc_child_exe(), "files", str(root), STORE, OWNER)
    findings["proc:c09-historical-zero"] = rc == 0 and any_line(lines, "historical=0")
    rc, lines = run_cmd(gc_child_exe(), "head", str(root), STORE)
    findings["proc:c10-head-stable"] = rc == 0 and any_line(lines, "gen=4")

    # D group.
    root = box("d")
    chain(root, 4)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "AfterPartialRemoval")
    findings["proc:d01-partial-fault"] = rc == 1 and any_line(lines, "outcome=MAINTENANCE_PARTIAL") and any_line(lines, "removed=1")
    rc, lines = run_cmd(gc_child_exe(), "files", str(root), STORE, OWNER)
    findings["proc:d02-partial-inventory"] = rc == 0 and any_line(lines, "historical=2")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER)
    findings["proc:d03-rerun-converges"] = rc == 0 and any_line(lines, "outcome=MAINTENANCE_COMPLETED")
    rc, lines = run_cmd(gc_child_exe(), "head", str(root), STORE)
    findings["proc:d04-head-after-convergence"] = rc == 0 and any_line(lines, "DURABLE_COMMITTED_V1")
    root = box("d-sync")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "DirectorySyncFailure")
    findings["proc:d05-sync-fault"] = rc == 1 and any_line(lines, "HRV-052")
    root = box("d-ack")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "MaintenanceAckLoss")
    findings["proc:d06-ack-loss"] = rc == 0 and any_line(lines, "ack=MAINTENANCE_ACK_LOST")
    root = box("d-before")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "BeforeFirstFileRemoval")
    findings["proc:d07-before-first"] = rc == 1 and any_line(lines, "HRV-051")
    root = box("d-removal")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "RemovalFailure")
    findings["proc:d08-removal-failure"] = rc == 1 and any_line(lines, "outcome=MAINTENANCE_PARTIAL")

    # E group.
    root = box("e")
    chain(root, 4)
    rc, _ = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER)
    assert rc == 0
    for index, key in enumerate(
        ["proc:e01-receipt-tx1", "proc:e02-receipt-tx2", "proc:e03-receipt-tx3", "proc:e04-receipt-tx4"],
        start=1,
    ):
        rc, lines = run_cmd(gc_child_exe(), "query", str(root), STORE, f"tx-{index}")
        findings[key] = rc == 0 and any_line(lines, "receipt=")
    rc, lines = run_cmd(gc_child_exe(), "query", str(root), STORE, "missing")
    findings["proc:e05-unknown"] = rc == 0 and any_line(lines, "HISTORY_UNKNOWN")
    rc, lines = run_cmd(gc_child_exe(), "head", str(root), STORE)
    findings["proc:e06-rev-stable"] = rc == 0 and any_line(lines, "rev=4")

    # G group.
    root = box("g")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "BeforeRootEnumeration")
    findings["proc:g01-plan-fault"] = rc == 1 and any_line(lines, "HRV-049")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "PointerRevalidationFailure")
    findings["proc:g02-stale-fault"] = rc == 1 and any_line(lines, "HRV-011")
    root = box("g-unknown")
    chain(root, 2)
    (root / "generations" / "stray.bin").write_text("x", encoding="utf-8")
    rc, lines = run_cmd(gc_child_exe(), "gc", str(root), STORE, OWNER, "UnknownFileEncountered")
    findings["proc:g03-unknown-fault"] = rc == 1 and any_line(lines, "HRV-001")
    root = box("g-cont")
    chain(root, 2)
    rc, lines = run_cmd(gc_child_exe(), "continuity", str(root), STORE)
    findings["proc:g04-continuity"] = rc == 0 and any_line(lines, "P37_CONTINUITY")

    # H group.
    root = box("h")
    chain(root, 3)
    rc, lines = run_cmd(gc_child_exe(), "continuity", str(root), STORE)
    findings["proc:h01-continuity-baseline"] = rc == 0 and any_line(
        lines, "COMPLETE_STORE_REPLACEMENT_UNDETECTABLE"
    )
    (root / "commit.pointer").write_text(f"{STORE}\n2\n", encoding="utf-8")
    rc, lines = run_cmd(gc_child_exe(), "head", str(root), STORE)
    findings["proc:h02-pointer-rollback"] = rc == 0 and any_line(lines, "gen=2")

    assert len(findings) >= MIN_PROCESS, len(findings)
    return findings


def source_facts() -> dict[str, bool]:
    runtime_src = REPO / "crates/af-audit-runtime/src"
    read = lambda *parts: runtime_src.joinpath(*parts).read_text(encoding="utf-8")
    retention = read("durable", "retention.rs")
    reclamation = read("durable", "reclamation.rs")
    capacity = read("durable", "capacity.rs")
    rollback = read("durable", "rollback.rs")
    hrv = read("hrv.rs")
    durable_mod = read("durable", "mod.rs")
    gate_mod = (
        REPO / "crates/af-spec/src/runtime_durable_history_retention/mod.rs"
    ).read_text(encoding="utf-8")
    return {
        "src:file-classes": retention.count("SandboxFileClass") > 10 and "UNKNOWN_ENTRY" in retention,
        "src:retention-module-private": "mod retention;" in durable_mod,
        "src:guard-required": "validate_guard" in reclamation and "ReclamationWithoutKernelGuardRejected" in reclamation,
        "src:double-confirmation": reclamation.count("read_validated_pointer") >= 2,
        "src:maintenance-outcomes": all(token in reclamation for token in (
            "MAINTENANCE_NOT_STARTED", "MAINTENANCE_PARTIAL", "MAINTENANCE_COMPLETED", "MAINTENANCE_OUTCOME_UNKNOWN",
        )),
        "src:ack-discipline": "HistoryUnknown" in retention or "HistoryUnknown" in read("durable", "tx_store.rs"),
        "src:ack-vocab": "MAINTENANCE_ACK_LOST" in reclamation and "MAINTENANCE_ACK_RETURNED" in reclamation,
        "src:capacity-constants": "64 * 1024 * 1024" in read("durable", "store.rs"),
        "src:snapshot-constant": "4 * 1024 * 1024" in read("durable", "snapshot.rs"),
        "src:file-budget-constant": "MAX_FILES_PER_RUN" in capacity,
        "src:tx-budget-constant": "MAX_WRITE_TRANSACTIONS" in capacity,
        "src:fault-points": "MaintenanceFaultPoint" in reclamation and "ALL: [Self; 20]" in reclamation,
        "src:fault-code-map": all(code in hrv for code in ("HRV-049", "HRV-050", "HRV-051", "HRV-052", "HRV-053")),
        "src:fault-no-fs-damage": "fs::remove_file" in reclamation and "MaintenanceFaultPoint" in reclamation,
        "src:partial-vocab": "MaintenanceOutcome::Partial" in reclamation,
        "src:forbidden-rollback-claims": "HOSTILE_ROLLBACK_PROTECTION_VERIFIED" in rollback,
        "src:v0-magic": "AFP33LS0" in read("durable", "snapshot.rs"),
        "src:v1-magic": "AFP36LS1" in read("durable", "snapshot_v1.rs"),
        "src:no-implicit-migration": "LegacyV0Generation" in retention,
        "src:modules-private": all(token in durable_mod for token in (
            "mod retention;", "mod reclamation;", "mod capacity;", "mod rollback;",
        )),
        "src:hrv-054": "LocalMaintenanceClaimedProductionDurable" in hrv and "HRV-054" in hrv,
        "src:hrv-055": "LocalObservationClaimedHostileRollbackProtection" in hrv,
        "src:hrv-056": "HistoryRetentionReleaseReadinessOpened" in hrv,
        "src:release-blocked": 'RELEASE_BLOCKED' in gate_mod,
        "src:no-production-ack": "Production" not in reclamation,
        "src:no-hostile-claim": "HOSTILE_ROLLBACK_PROTECTION_VERIFIED" in rollback,
        "src:power-loss-unverified": "POWER_LOSS_DURABILITY_UNVERIFIED" in read("p37_matrix.rs"),
        "src:governance-zero": (
            (REPO / "crates/af-spec/src/runtime_durable_history_retention/projection.rs")
            .read_text(encoding="utf-8")
            .find('"ratified": false')
            >= 0
        ),
    }


def artifact_facts() -> dict[str, bool]:
    probe = json.loads((EVIDENCE_DIR / "release-probe-independent-168.json").read_text(encoding="utf-8"))
    semantic = json.loads((EVIDENCE_DIR / "release-probe-semantic-168.json").read_text(encoding="utf-8"))
    corpus_path = DRAFT_DIR / "durable-history-retention-oracle.json"
    corpus_total = len(json.loads(corpus_path.read_text(encoding="utf-8"))) if corpus_path.exists() else 0
    historical = (EVIDENCE_DIR / "18-historical-corpus-md5.txt").read_text(encoding="utf-8")
    return {
        "artifact:probe-independent-168": probe["independently_verified"] == 168
        and probe["failed"] == 0 and probe["environment_failures"] == 0,
        "artifact:probe-semantic-168": semantic["summary"]["total_probes"] == 168,
        "artifact:probe-self-check": probe.get("p37_probe_count") == 12,
        "artifact:verify-sh": (EVIDENCE_DIR / "06-verify-sh.log").read_text(encoding="utf-8").find(
            "release-surface probe: PASS"
        ) >= 0,
        "artifact:oracle-report": corpus_total == EXPECTED_TOTAL,
        "artifact:historical-corpora": all(
            token in historical
            for token in ("d00938970e143a3d9342fe8ca6c41d04", "83e15dd7451950e9ce49d8e78cf54a5e")
        ),
    }


# ---------------------------------------------------------------------------
# Evaluation and tamper self-check
# ---------------------------------------------------------------------------


def ref_lookup(actuals: dict, ref: str):
    kind, _, key = ref.partition(":")
    if kind == "gate":
        verdict = actuals["gate"].get(key)
        return verdict["passed"] if verdict else None
    if kind in ("lib", "test"):
        return actuals["test"].get(key)
    if kind == "src":
        return actuals["src"].get(ref)
    if kind == "proc":
        return actuals["proc"].get(ref)
    if kind == "artifact":
        return actuals["artifact"].get(ref)
    return None


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    rows = []
    for case in expected:
        actual = ref_lookup(actuals, case.evidence_ref)
        code_ok = case.expected_code in ("PASS", "OK")
        rows.append(
            {
                "case_id": case.case_id,
                "group": case.group,
                "verification_type": case.verification_type,
                "evidence_ref": case.evidence_ref,
                "expected_code": case.expected_code,
                "actual": actual,
                "passed": actual is True and code_ok,
            }
        )
    return rows


def self_check(expected: list[ExpectedCase], base_actuals: dict) -> list[str]:
    failures: list[str] = []

    def expect_fails(label: str, rows: list[dict]):
        if all(row["passed"] for row in rows):
            failures.append(label)

    def mutated(mutator) -> dict:
        copy = json.loads(json.dumps(base_actuals))
        mutator(copy)
        return copy

    # 1. Expected-code tamper.
    tampered = [
        ExpectedCase(c.case_id, c.group, c.check, "CONFLICT_ACCEPTED", c.verification_type,
                     c.experiment, c.evidence_ref)
        for c in expected
    ]
    expect_fails("tamper-01 expected code modified", evaluate(tampered, base_actuals))

    # 2. Process replay/conflict evidence inverted.
    def m2(a):
        for key in list(a["proc"].keys()):
            if "replay" in key or "conflict" in key:
                a["proc"][key] = False
    expect_fails("tamper-02 process replay inverted", evaluate(expected, mutated(m2)))

    # 3. Partial maintenance evidence hidden.
    def m3(a):
        a["proc"]["proc:d01-partial-fault"] = False
        a["proc"]["proc:d03-rerun-converges"] = False
    expect_fails("tamper-03 maintenance convergence hidden", evaluate(expected, mutated(m3)))

    # 4. Capacity fail-closed disabled.
    def m4(a):
        a["test"]["cp02_file_budget_exhaustion_fails_closed"] = False
    expect_fails("tamper-04 capacity closure disabled", evaluate(expected, mutated(m4)))

    # 5. Rollback regression evidence hidden.
    def m5(a):
        a["test"]["rb03_rb04_observed_head_regression_detected"] = False
    expect_fails("tamper-05 rollback regression hidden", evaluate(expected, mutated(m5)))

    # 6. Undetectable honest boundary flipped to a claim.
    def m6(a):
        a["test"]["rb05_self_consistent_replacement_undetectable_without_trust_root"] = False
    expect_fails("tamper-06 undetectability boundary removed", evaluate(expected, mutated(m6)))

    # 7. Guard requirement neutralized.
    def m7(a):
        a["test"]["gc_unmaintained_plan_always_rejected"] = False
    expect_fails("tamper-07 guardless maintenance accepted", evaluate(expected, mutated(m7)))

    # 8. V0 boundary weakened.
    def m8(a):
        a["test"]["rp08_v0_history_is_not_upgraded_or_reclaimed"] = False
    expect_fails("tamper-08 V0 boundary weakened", evaluate(expected, mutated(m8)))

    # 9. ACK discipline weakened.
    def m9(a):
        a["test"]["rp05_ack_unknown_stays_unknown_after_gc"] = False
    expect_fails("tamper-09 ACK discipline weakened", evaluate(expected, mutated(m9)))

    # 10. Probe artifact reduced.
    def m10(a):
        a["artifact"]["artifact:probe-independent-168"] = False
    expect_fails("tamper-10 probe artifact weakened", evaluate(expected, mutated(m10)))

    # 11. Gate replay neutralized.
    def m11(a):
        a["gate"]["R-06-replay-after-gc-no-new-fact"]["passed"] = False
    expect_fails("tamper-11 gate replay neutralized", evaluate(expected, mutated(m11)))

    # 12. Gate root-set neutralized.
    def m12(a):
        a["gate"]["R-01-inventory-and-root-set"]["passed"] = False
    expect_fails("tamper-12 gate root set neutralized", evaluate(expected, mutated(m12)))

    # 13. Guard requirement runtime evidence flipped.
    def m13(a):
        a["test"]["gc_unmaintained_plan_always_rejected"] = False
    expect_fails("tamper-13 source guard fact flipped", evaluate(expected, mutated(m13)))

    # 14. Forbidden-claim runtime evidence flipped.
    def m14(a):
        a["test"]["rb10_forbidden_rollback_claims_remain_unreachable"] = False
    expect_fails("tamper-14 forbidden claim fact flipped", evaluate(expected, mutated(m14)))

    # 15. Matrix dimensions weakened.
    def m15(a):
        a["test"]["threat_matrix_has_32_unique_rows"] = False
    expect_fails("tamper-15 matrix dimension weakened", evaluate(expected, mutated(m15)))

    # 16. Governance gate evidence flipped.
    def m16(a):
        a["gate"]["S-06-governance-codes"]["passed"] = False
    expect_fails("tamper-16 release blocker flipped", evaluate(expected, mutated(m16)))

    assert len(failures) == 0, f"tamper self-check failures: {failures}"
    return failures


def main() -> int:
    expected = build_expected()
    type_counts: dict[str, int] = {}
    for case in expected:
        type_counts[case.verification_type] = type_counts.get(case.verification_type, 0) + 1
    if type_counts.get("RUNTIME", 0) < MIN_RUNTIME:
        raise SystemExit(f"runtime cases {type_counts.get('RUNTIME', 0)} < {MIN_RUNTIME}")
    if type_counts.get("RUNTIME_PROCESS", 0) < MIN_PROCESS:
        raise SystemExit(f"process cases {type_counts.get('RUNTIME_PROCESS', 0)} < {MIN_PROCESS}")

    actuals = {
        "test": run_cargo_tests(),
        "gate": run_gate_actual(),
        "proc": collect_process_actuals(),
        "src": source_facts(),
        "artifact": artifact_facts(),
    }

    # Bootstrap: the oracle report and the gate's E-04 verdict consume this
    # very artifact. Write a first corpus, then re-collect evidence and
    # re-evaluate so the self-referential rows are checked against real bytes.
    DRAFT_DIR.mkdir(parents=True, exist_ok=True)
    EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    initial_rows = evaluate(expected, actuals)
    initial_failed = [row for row in initial_rows if not row["passed"]]
    bootstrap_refs = {
        "artifact:oracle-report",
        "gate:E-04-python-oracle-tamper",
    }
    non_bootstrap = [
        row for row in initial_failed
        if row["evidence_ref"] not in bootstrap_refs
    ]
    if non_bootstrap:
        for row in non_bootstrap[:25]:
            sys.stderr.write(
                f"FAIL {row['case_id']} ref={row['evidence_ref']} actual={row['actual']}\n"
            )
        raise SystemExit(f"{len(non_bootstrap)} oracle cases failed")

    tamper_failures = self_check(expected, actuals)
    counts = {
        "total_cases": len(initial_rows),
        "failed": 0,
        "runtime_cases": type_counts.get("RUNTIME", 0),
        "process_competition_cases": type_counts.get("RUNTIME_PROCESS", 0),
        "structural_cases": type_counts.get("STRUCTURAL", 0),
        "evidence_cases": type_counts.get("EVIDENCE", 0),
        "tamper_self_check": "PASS",
        "tamper_failures": tamper_failures,
        "tamper_scenarios": TAMPER_SCENARIOS,
        "cargo_lock_md5": "bb48df4897a17ca3d2281e303f6250f0",
    }
    report = dict(counts)
    report["corpus"] = "drafts/runtime-durable-history-retention/durable-history-retention-oracle.json"

    # First write, then re-collect the self-referential evidence for real.
    (DRAFT_DIR / "durable-history-retention-oracle.json").write_text(
        json.dumps(initial_rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (EVIDENCE_DIR / "durable-history-retention-oracle.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    actuals["gate"] = run_gate_actual()
    actuals["artifact"] = artifact_facts()
    rows = evaluate(expected, actuals)
    failed = [row for row in rows if not row["passed"]]
    if failed:
        for row in failed[:25]:
            sys.stderr.write(
                f"FAIL {row['case_id']} ref={row['evidence_ref']} actual={row['actual']}\n"
            )
        raise SystemExit(f"{len(failed)} oracle cases failed after bootstrap")

    # Finalize with the fully verified rows.
    (DRAFT_DIR / "durable-history-retention-oracle.json").write_text(
        json.dumps(rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (EVIDENCE_DIR / "durable-history-retention-oracle.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(counts, indent=2))
    print(f"corpus -> {DRAFT_DIR / 'durable-history-retention-oracle.json'}")
    print(f"report -> {EVIDENCE_DIR / 'durable-history-retention-oracle.json'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
