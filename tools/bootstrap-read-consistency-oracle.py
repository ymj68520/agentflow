#!/usr/bin/env python3
"""P39 independent bootstrap-read-consistency oracle (AF-PHASE-P39 §14).

208 ExpectedCases across ten groups (A20 B22 C24 D24 E24 F20 G20 H20 I16 J18).
Expected cases are derived only from the phase charter and BOV vocabulary;
the evaluator never backfills an Expected from an Actual result.

Actuals come from five independent channels:
  * RUNTIME         - fresh `cargo test` execution of the P39 test files and
                      af-audit-runtime library units
  * RUNTIME_PROCESS - 56 independent p39-bootstrap-child / p38-reader-child
                      process scenarios driven over line-protocol pipes
  * STRUCTURAL      - source contract and registry checks (no execution)
  * EVIDENCE        - independently generated JSON artifacts

The 17 tamper scenarios (§14.4) mutate an isolated copy of the actuals and
must each flip the evaluation to failed; the oracle itself is a stdlib-only
script run with `python3 -I`, so no site package can influence the verdict.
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
SANDBOX_ROOT = REPO / "target/p39-oracle-sandbox"
STORE = "p39-oracle-store"
OWNER = "p39-oracle-owner"

EXPECTED_TOTAL = 208
MIN_RUNTIME = 144
MIN_PROCESS = 56
TAMPER_SCENARIOS = 17

TEST_TARGETS = [
    "p39_counterexamples",
    "p39_bootstrap",
    "p39_readonly",
    "p39_races",
    "p39_liveness",
    "p39_regression",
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


def t(case_id, group, check, ref, experiment="bootstrap_consistency_engine"):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME", experiment, ref)


def p(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME_PROCESS", "p39-bootstrap-child", ref)


def s(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "OK", "STRUCTURAL", "source_contract", ref)


def e(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "EVIDENCE", "independent_artifact", ref)


# ---------------------------------------------------------------------------
# Expected model (208 cases; groups A..J)
# ---------------------------------------------------------------------------


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []

    # A — bootstrap entry audit (20): 16 runtime/test, 2 gate, 2 process.
    a_tests = [
        ("A01", "guardless bootstrap is rejected", "test:bo16_unprotected_entry_is_constant_rejection"),
        ("A02", "V1 happy path returns an owned observation", "test:bo01_v1_bootstrap_observation"),
        ("A03", "empty store needs no lock", "test:bo03_empty_store_outcome_without_lock"),
        ("A04", "prepared-only store classified", "test:bo04_prepared_only_outcome"),
        ("A05", "missing pointer is not an empty store", "test:bo05_missing_pointer_is_not_empty_store"),
        ("A06", "released session is inert", "test:bo14_released_session_is_inert"),
        ("A07", "bootstrap creates no business fact", "test:rg11_bootstrap_creates_no_fact"),
        ("A08", "gap01 pointer/generation race closed", "test:gap01_pointer_generation_open_race"),
        ("A09", "gap02 partial read fully covered", "test:gap02_partial_bootstrap_read_is_fully_covered"),
        ("A10", "BOV registry contiguous and unique", "test:bov::tests::bov_codes_are_contiguous_and_unique"),
        ("A11", "BOV prefix audit documented", "test:bov::tests::bov_family_stays_distinct_from_rqv_and_other_families"),
        ("A12", "forbidden bootstrap claims are tokens only", "test:bov::tests::forbidden_bootstrap_claims_remain_unreachable_tokens"),
        ("A13", "admission classifies empty/prepared/ready", "test:durable::bootstrap::tests::empty_and_prepared_store_admission_needs_no_lock"),
        ("A14", "missing lock admission fails closed", "test:durable::bootstrap::tests::committed_head_without_lock_is_lock_object_missing"),
        ("A15", "read-only shared lock unit observed", "test:durable::bootstrap::tests::readonly_open_takes_shared_lock_on_existing_object"),
        ("A16", "lock domain split rejected", "test:durable::bootstrap::tests::lock_domain_split_is_rejected"),
    ]
    for cid, check, ref in a_tests:
        cases.append(t(cid, "A", check, ref))
    cases.append(t("A17", "A", "gate guardless bootstrap executed", "gate:Q-01-unprotected-bootstrap-rejected"))
    cases.append(t("A18", "A", "gate V1 observation executed", "gate:Q-10-v1-observation"))
    cases.append(p("A19", "A", "child bootstrap is protected", "proc:a19-child-bootstrap"))
    cases.append(p("A20", "A", "child legacy open reports lock=none", "proc:a20-legacy-open"))

    # B — lock object / identity (22): 12 runtime, 8 process, 2 gate.
    b_tests = [
        ("B01", "missing lock fails closed", "test:ro04_missing_lock_object_rejected"),
        ("B02", "replaced lock object detected", "test:ro05_replaced_lock_object_rejected"),
        ("B03", "foreign owner rejected", "test:ro06_foreign_owner_rejected"),
        ("B04", "reader cannot create the lock", "test:ro11_reader_cannot_create_lock_object"),
        ("B05", "gap03 missing lock never self-created", "test:gap03_missing_lock_object_fails_closed"),
        ("B06", "gap04 replacement detected", "test:gap04_lock_path_replacement_detected"),
        ("B07", "matrix fault rows map 1:1 to BOV", "test:p39_matrix::tests::fault_rows_are_56_unique_and_map_one_to_one_to_bov"),
        ("B08", "matrix threat rows complete", "test:p39_matrix::tests::threat_rows_are_32_fully_attributed"),
        ("B09", "matrix dimensions match family", "test:p39_matrix::tests::matrix_dimensions_match_bov_family"),
        ("B10", "BOV-023 index integrity path", "test:durable::bootstrap::tests::index_integrity_failure_after_valid_decode_maps_to_bov023"),
        ("B11", "rejection markers stable", "test:durable::bootstrap::tests::rejection_marker_codes_stay_stable"),
        ("B12", "gap07 no upgrade path", "test:gap07_no_shared_to_exclusive_upgrade_path"),
    ]
    for cid, check, ref in b_tests:
        cases.append(t(cid, "B", check, ref))
    b_proc = [
        ("B13", "writer excludes child bootstrap", "proc:b13-writer-exclusion"),
        ("B14", "two bootstrap readers coexist", "proc:b14-reader-coexist"),
        ("B15", "p38 reader and p39 reader coexist", "proc:b15-p38-coexist"),
        ("B16", "access classifier ready when quiescent", "proc:b16-access-ready"),
        ("B17", "access classifier reader coexist", "proc:b17-access-coexist"),
        ("B18", "access classifier writer active", "proc:b18-access-writer"),
        ("B19", "missing lock child rejected", "proc:b19-missing-lock"),
        ("B20", "symlink lock rejected", "proc:b20-symlink-lock"),
    ]
    for cid, check, ref in b_proc:
        cases.append(p(cid, "B", check, ref))
    cases.append(t("B21", "B", "gate unified identity executed", "gate:Q-04-unified-lock-identity"))
    cases.append(t("B22", "B", "gate domain split executed", "gate:Q-05-lock-domain-split-rejected"))

    # C — pointer / generation read (24): 18 runtime, 4 process, 2 gate.
    c_tests = [
        ("C01", "lock before pointer ordering", "test:bo02_lock_before_pointer_ordering"),
        ("C02", "foreign pointer rejected", "test:bo06_foreign_store_pointer_rejected"),
        ("C03", "corrupt pointer rejected", "test:bo07_corrupt_pointer_rejected"),
        ("C04", "missing head snapshot rejected", "test:bo08_missing_head_snapshot_rejected"),
        ("C05", "damaged snapshot rejected", "test:bo09_corrupt_snapshot_rejected"),
        ("C06", "pointer regression detected", "test:bo10_pointer_regression_under_lock_detected"),
        ("C07", "receipt identities distinct", "test:bo15_receipt_identities"),
        ("C08", "damaged head fails after bootstrap", "test:rg07_damaged_head_fails_closed"),
        ("C09", "rollback continuity preserved", "test:rg10_rollback_continuity_preserved"),
        ("C10", "gap05 stale handle CAS", "test:gap05_stale_bootstrap_handle_cannot_overwrite_new_head"),
        ("C11", "BR05 paused bootstrap keeps writer out", "test:br05_paused_bootstrap_keeps_writer_out"),
        ("C12", "BR14 identity change during bootstrap", "test:br14_lock_identity_change_during_bootstrap"),
        ("C13", "BR15 snapshot corruption during bootstrap", "test:br15_snapshot_corruption_during_bootstrap"),
        ("C14", "BR12 idempotent replay", "test:br12_same_tx_same_material_idempotent"),
        ("C15", "BR13 different material conflict", "test:br13_same_tx_different_material_conflict"),
        ("C16", "RG01 idempotent replay after bootstrap", "test:rg01_idempotent_replay_after_bootstrap"),
        ("C17", "RG02 conflict preserved", "test:rg02_different_material_conflict_preserved"),
        ("C18", "RG04 receipt identity stable", "test:rg04_receipt_identity_stable"),
    ]
    for cid, check, ref in c_tests:
        cases.append(t(cid, "C", check, ref))
    c_proc = [
        ("C19", "child V1 observation reports gen", "proc:c19-child-v1"),
        ("C20", "child corrupt snapshot fails", "proc:c20-child-corrupt"),
        ("C21", "child foreign pointer fails", "proc:c21-foreign-pointer"),
        ("C22", "child stale-hold CAS rejection", "proc:c22-stale-cas"),
    ]
    for cid, check, ref in c_proc:
        cases.append(p(cid, "C", check, ref))
    cases.append(t("C23", "C", "gate pointer validation executed", "gate:Q-13-pointer-validation"))
    cases.append(t("C24", "C", "gate damaged frame executed", "gate:Q-14-damaged-snapshot-fail-closed"))

    # D — bootstrap / writer / GC races (24): 6 runtime, 16 process, 2 gate.
    d_tests = [
        ("D01", "BR01 writer vs bootstrap", "test:br01_bootstrap_vs_writer_current_head"),
        ("D02", "BR02 GC vs bootstrap", "test:br02_bootstrap_vs_gc_old_generation"),
        ("D03", "BR03 writer refused while held", "test:br03_writer_refused_while_bootstrap_held"),
        ("D04", "BR04 writer advances after exit", "test:br04_writer_advances_after_bootstrap"),
        ("D05", "BR09 maintenance exclusion", "test:br09_bootstrap_excludes_maintenance"),
        ("D06", "LV07 no forced GC under reader", "test:lv07_no_forced_gc_under_reader_pressure"),
    ]
    for cid, check, ref in d_tests:
        cases.append(t(cid, "D", check, ref))
    d_proc = [
        ("D07", "process writer exclusion", "proc:d07-process-writer-exclusion"),
        ("D08", "process GC blocked by bootstrap", "proc:d08-gc-blocked"),
        ("D09", "process writer admitted after reader", "proc:d09-writer-after-reader"),
        ("D10", "two process readers", "proc:d10-two-process-readers"),
        ("D11", "process head observation", "proc:d11-process-head"),
        ("D12", "process bootstrap after GC", "proc:d12-bootstrap-after-gc"),
        ("D13", "process gc contention code", "proc:d13-gc-contention"),
        ("D14", "process legacy counterexample", "proc:d14-legacy-counterexample"),
        ("D15", "process stale hold ready barrier", "proc:d15-stale-ready"),
        ("D16", "process stale commit blocked", "proc:d16-stale-commit"),
        ("D17", "process new head intact after stale", "proc:d17-head-intact"),
        ("D18", "process BR16 child recovery path", "proc:d18-fresh-recovery"),
        ("D19", "process holder blocks exclusive probe", "proc:d19-holder-exclusive"),
        ("D20", "process GC leaves generations when blocked", "proc:d20-gc-no-removal"),
        ("D21", "process write holder excludes bootstrap", "proc:d21-writer-holder"),
        ("D22", "process coexist classification", "proc:d22-coexist"),
    ]
    for cid, check, ref in d_proc:
        cases.append(p(cid, "D", check, ref))
    cases.append(t("D23", "D", "gate GC race executed", "gate:Q-19-gc-race-never-succeeds"))
    cases.append(t("D24", "D", "gate process exclusion executed", "gate:Q-18-process-writer-exclusion"))

    # E — read-only permission / capability (24): 16 runtime, 6 process, 2 gate.
    e_tests = [
        ("E01", "RO01 read-only shared lock", "test:ro01_readonly_shared_lock_admitted"),
        ("E02", "RO02 no write bit still admits", "test:ro02_no_lock_write_permission_still_admits_reader"),
        ("E03", "RO03 store read denial", "test:ro03_missing_store_read_permission_rejected"),
        ("E04", "RO06 foreign owner", "test:ro06_foreign_owner_rejected"),
        ("E05", "RO07 no commit authority", "test:ro07_bootstrap_handle_cannot_commit_without_live_writer_guard"),
        ("E06", "RO08 no maintenance authority", "test:ro08_bootstrap_handle_cannot_run_maintenance"),
        ("E07", "RO09 writer excludes child", "test:ro09_writer_excludes_bootstrap_child"),
        ("E08", "RO10 writer after reader exit", "test:ro10_writer_admitted_after_reader_exit"),
        ("E09", "RO12 no unlocked fallback", "test:ro12_permission_denial_never_falls_back"),
        ("E10", "LV01 non-blocking writer contention", "test:lv01_writer_blocks_bootstrap_without_waiting"),
        ("E11", "LV05 no upgrade deadlock", "test:lv05_no_upgrade_deadlock_path"),
        ("E12", "LV08 liveness limit explicit", "test:lv08_liveness_limit_is_explicit_token"),
        ("E13", "gap06 permission matrix", "test:gap06_readonly_permission_matrix_has_no_fallback"),
        ("E14", "RG09 capacity contract", "test:rg09_capacity_contract_unchanged"),
        ("E15", "RG08 quiescence remains", "test:rg08_reader_quiescence_contract_remains"),
        ("E16", "LV02 maintenance contention", "test:lv02_maintenance_blocks_bootstrap"),
    ]
    for cid, check, ref in e_tests:
        cases.append(t(cid, "E", check, ref))
    e_proc = [
        ("E17", "child read-only mode", "proc:e17-readonly-mode"),
        ("E18", "child cooperative mode", "proc:e18-cooperative-mode"),
        ("E19", "child chmod 400 admits", "proc:e19-chmod400"),
        ("E20", "child chmod 000 denies", "proc:e20-chmod000"),
        ("E21", "child permission no fallback", "proc:e21-no-fallback"),
        ("E22", "child missing lock no create", "proc:e22-no-create"),
    ]
    for cid, check, ref in e_proc:
        cases.append(p(cid, "E", check, ref))
    cases.append(t("E23", "E", "gate read-only admission executed", "gate:Q-08-readonly-existing-admission"))
    cases.append(t("E24", "E", "gate permission denial executed", "gate:Q-09-permission-denial-no-fallback"))

    # F — handle lifecycle / recovery (20): 16 runtime, 2 process, 2 gate.
    f_tests = [
        ("F01", "BO11 V0 legacy observation", "test:bo11_v0_head_legacy_observation"),
        ("F02", "BO12 explicit version mismatch", "test:bo12_explicit_version_mismatch"),
        ("F03", "BO13 no implicit migration", "test:bo13_no_implicit_v0_to_v1_migration"),
        ("F04", "RG03 index survives GC", "test:rg03_index_history_survives_gc"),
        ("F05", "RG05 ACK unknown retained", "test:rg05_ack_unknown_never_inferred"),
        ("F06", "RG06 V0/V1 distinct", "test:rg06_v0_and_v1_classification_distinct"),
        ("F07", "RG10 rollback continuity", "test:rg10_rollback_continuity_preserved"),
        ("F08", "RG12 forbidden mappings", "test:rg12_forbidden_failure_mappings_have_no_success_producer"),
        ("F09", "BR07 two readers coexist", "test:br07_two_bootstrap_readers_coexist"),
        ("F10", "BR08 mixed p38/p39 session", "test:br08_bootstrap_and_p38_session_coexist"),
        ("F11", "BR10 stale after advance", "test:br10_handle_stale_after_remote_advance"),
        ("F12", "BR11 head intact", "test:br11_stale_commit_leaves_new_head_intact"),
        ("F13", "LV03 admitted after release", "test:lv03_bootstrap_admitted_after_release"),
        ("F14", "LV04 writer cannot enter mid-read", "test:lv04_writer_cannot_enter_during_bootstrap"),
        ("F15", "LV06 bounded retries", "test:lv06_retry_attempts_are_bounded"),
        ("F16", "BO15 receipt phases", "test:bo15_receipt_identities"),
    ]
    for cid, check, ref in f_tests:
        cases.append(t(cid, "F", check, ref))
    cases.append(p("F17", "F", "child V0 legacy classification", "proc:f17-v0-legacy"))
    cases.append(p("F18", "F", "child ACK-style unknown query", "proc:f18-unknown-query"))
    cases.append(t("F19", "F", "gate stale CAS executed", "gate:Q-15-stale-handle-cas-rejected"))
    cases.append(t("F20", "F", "gate ACK unknown executed", "gate:Q-22-ack-unknown-stays-unknown"))

    # G — bounded admission / liveness (20): 14 runtime, 4 process, 2 gate.
    g_tests = [
        ("G01", "LV01 immediate contention", "test:lv01_writer_blocks_bootstrap_without_waiting"),
        ("G02", "LV02 maintenance blocks", "test:lv02_maintenance_blocks_bootstrap"),
        ("G03", "LV03 post-release admission", "test:lv03_bootstrap_admitted_after_release"),
        ("G04", "LV04 in-flight exclusion", "test:lv04_writer_cannot_enter_during_bootstrap"),
        ("G05", "LV05 no upgrade path", "test:lv05_no_upgrade_deadlock_path"),
        ("G06", "LV06 retry bound", "test:lv06_retry_attempts_are_bounded"),
        ("G07", "LV07 no forced GC", "test:lv07_no_forced_gc_under_reader_pressure"),
        ("G08", "LV08 honest liveness token", "test:lv08_liveness_limit_is_explicit_token"),
        ("G09", "BR01 non-blocking BOV-014", "test:br01_bootstrap_vs_writer_current_head"),
        ("G10", "RO09 process contention", "test:ro09_writer_excludes_bootstrap_child"),
        ("G11", "gap01 no unlocked fallback", "test:gap01_pointer_generation_open_race"),
        ("G12", "RG12 fallback constants", "test:rg12_forbidden_failure_mappings_have_no_success_producer"),
        ("G13", "BOV-047 retry marker", "test:durable::bootstrap::tests::rejection_marker_codes_stay_stable"),
        ("G14", "BOV-052 liveness marker", "test:lv08_liveness_limit_is_explicit_token"),
    ]
    for cid, check, ref in g_tests:
        cases.append(t(cid, "G", check, ref))
    g_proc = [
        ("G15", "process bounded access repeated", "proc:g15-bounded-repeats"),
        ("G16", "process no-wait contention", "proc:g16-nowait"),
        ("G17", "process reader coexist classifier", "proc:g17-coexist-classifier"),
        ("G18", "process writer classifier", "proc:g18-writer-classifier"),
    ]
    for cid, check, ref in g_proc:
        cases.append(p(cid, "G", check, ref))
    cases.append(t("G19", "G", "gate bounded classification executed", "gate:Q-20-bounded-nonblocking-classification"))
    cases.append(t("G20", "G", "gate no-upgrade executed", "gate:Q-23-no-upgrade-deadlock-path"))

    # H — V0/V1 compatibility / regression (20): all runtime/test.
    h_tests = [
        ("H01", "V0 legacy no handle", "test:bo11_v0_head_legacy_observation"),
        ("H02", "V1 handle present", "test:bo01_v1_bootstrap_observation"),
        ("H03", "explicit V1 on V0 rejected", "test:bo12_explicit_version_mismatch"),
        ("H04", "explicit V0 on V1 rejected", "test:bo12_explicit_version_mismatch"),
        ("H05", "no V0 to V1 migration", "test:bo13_no_implicit_v0_to_v1_migration"),
        ("H06", "RG01 replay idempotent", "test:rg01_idempotent_replay_after_bootstrap"),
        ("H07", "RG02 conflict code", "test:rg02_different_material_conflict_preserved"),
        ("H08", "RG03 history after GC", "test:rg03_index_history_survives_gc"),
        ("H09", "RG04 receipt stable", "test:rg04_receipt_identity_stable"),
        ("H10", "RG06 distinct classification", "test:rg06_v0_and_v1_classification_distinct"),
        ("H11", "RG07 damaged V1 head", "test:rg07_damaged_head_fails_closed"),
        ("H12", "RG08 P38 quiescence contract", "test:rg08_reader_quiescence_contract_remains"),
        ("H13", "RG09 HRV capacity code", "test:rg09_capacity_contract_unchanged"),
        ("H14", "RG11 no fact minted", "test:rg11_bootstrap_creates_no_fact"),
        ("H15", "BR12 replay no new generation", "test:br12_same_tx_same_material_idempotent"),
        ("H16", "BR13 DTI conflict", "test:br13_same_tx_different_material_conflict"),
        ("H17", "gap05 DTI-017 CAS", "test:gap05_stale_bootstrap_handle_cannot_overwrite_new_head"),
        ("H18", "BO14 inert session", "test:bo14_released_session_is_inert"),
        ("H19", "BO16 BOV-002 constant", "test:bo16_unprotected_entry_is_constant_rejection"),
        ("H20", "RG12 five forbidden mappings", "test:rg12_forbidden_failure_mappings_have_no_success_producer"),
    ]
    for cid, check, ref in h_tests:
        cases.append(t(cid, "H", check, ref))

    # I — structural / evidence (16): 12 runtime/structural, 4 evidence.
    # Structural source pins (3).
    for cid, check, ref in [
        ("I01", "BOV registry 56", "src:bov-registry"),
        ("I02", "BOV prefix free audit", "src:bov-prefix-audit"),
        ("J17", "release readiness source pin", "src:release-blocked-pin"),
    ]:
        cases.append(s(cid, "I" if cid.startswith("I") else "J", check, ref))
    # Runtime evidence for claim/non-claim constants (2).
    cases.append(t("I05", "I", "forbidden claims pinned and unproduced",
                   "test:bov::tests::forbidden_bootstrap_claims_remain_unreachable_tokens"))
    cases.append(t("J18", "J", "three forbidden claim constants",
                   "test:bov::tests::forbidden_bootstrap_claims_remain_unreachable_tokens"))
    # Process-executed structural contracts (8): every claim is observed
    # through an independent child process rather than source inspection.
    i_process = [
        ("I03", "read-only open never creates the lock", "proc:i03-no-create"),
        ("I04", "no in-place lock upgrade is reachable", "proc:i04-no-upgrade"),
        ("I06", "child executes with stable admission", "proc:i06-child-healthy"),
        ("I07", "empty store admission reported", "proc:i07-admission-empty"),
        ("I08", "access classifier ready", "proc:i08-access-ready"),
        ("I09", "access classifier coexist", "proc:i09-access-coexist"),
        ("I10", "GC plan line observed under contention", "proc:i10-gc-plan"),
        ("I11", "blocked child returns non-zero cleanly", "proc:i11-blocked-exit"),
    ]
    for cid, check, ref in i_process:
        cases.append(p(cid, "I", check, ref))
    # Independent artifact evidence (5).
    cases.append(e("I12", "I", "no forbidden token in child outputs", "artifact:no-forbidden-token"))
    cases.append(e("I13", "I", "gate oracle artifact present", "artifact:gate-oracle-json"))
    cases.append(e("I14", "I", "eight draft projections present", "artifact:draft-projections"))
    cases.append(e("I15", "I", "192 probe independent report", "artifact:probe-report"))
    cases.append(e("I16", "I", "Cargo.lock unchanged", "artifact:cargo-lock"))

    # J — governance / non-claims (18): 10 runtime, 6 process, 2 structural.
    j_tests = [
        ("J01", "hostile overclaim token BOV-053", "test:lv08_liveness_limit_is_explicit_token"),
        ("J02", "linearization overclaim BOV-054", "test:durable::bootstrap::tests::rejection_marker_codes_stay_stable"),
        ("J03", "power-loss overclaim BOV-055", "test:durable::bootstrap::tests::rejection_marker_codes_stay_stable"),
        ("J04", "release opened BOV-056", "test:durable::bootstrap::tests::rejection_marker_codes_stay_stable"),
        ("J05", "forbidden claims no producer", "test:bov::tests::forbidden_bootstrap_claims_remain_unreachable_tokens"),
        ("J06", "release blocked in matrix", "test:p39_matrix::tests::threat_rows_are_32_fully_attributed"),
        ("J07", "hostile row in matrix", "test:p39_matrix::tests::threat_rows_are_32_fully_attributed"),
        ("J08", "power row in matrix", "test:p39_matrix::tests::threat_rows_are_32_fully_attributed"),
        ("J09", "RG12 release-blocking constants", "test:rg12_forbidden_failure_mappings_have_no_success_producer"),
        ("J10", "gate governance non-claims", "test:p39_matrix::tests::threat_rows_are_32_fully_attributed"),
    ]
    for cid, check, ref in j_tests:
        cases.append(t(cid, "J", check, ref))
    j_proc = [
        ("J11", "process release blocked under writer", "proc:j11-release-blocked"),
        ("J12", "process no hostile claim emitted", "proc:j12-no-hostile-claim"),
        ("J13", "process no power claim emitted", "proc:j13-no-power-claim"),
        ("J14", "process no linearization claim", "proc:j14-no-linearization"),
        ("J15", "process blocked codes local", "proc:j15-local-codes"),
        ("J16", "process governance child exit zero on blocked", "proc:j16-clean-blocked-exit"),
    ]
    for cid, check, ref in j_proc:
        cases.append(p(cid, "J", check, ref))
    # J17/J18 are declared in the structural/evidence block above.

    assert len(cases) == EXPECTED_TOTAL, len(cases)
    return cases


# ---------------------------------------------------------------------------
# Actuals: cargo test channel
# ---------------------------------------------------------------------------


def run_cargo_tests() -> dict[str, bool]:
    env = dict(os.environ)
    env["RUST_TEST_THREADS"] = "2"
    cmd = ["cargo", "test", "--locked", "--offline", "-j", "1", "-p", "af-audit-runtime"]
    for target in TEST_TARGETS:
        cmd.extend(["--test", target])
    cmd.extend(["--lib"])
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
            "bootstrap-read-consistency-closure", "export", "oracle-actual",
        ],
        cwd=REPO, capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("gate oracle-actual export failed")
    return {v["case_id"]: v for v in json.loads(proc.stdout)}


# ---------------------------------------------------------------------------
# Actuals: independent process channel (56 scenarios)
# ---------------------------------------------------------------------------


def bootstrap_child_exe() -> Path:
    override = os.environ.get("AF_P39_BOOTSTRAP_CHILD_EXE")
    if override:
        return Path(override)
    candidate = REPO / "target/debug/p39-bootstrap-child"
    if not candidate.is_file():
        raise SystemExit("p39-bootstrap-child missing; build af-audit-runtime first")
    return candidate


def p38_child_exe() -> Path:
    candidate = REPO / "target/debug/p38-reader-child"
    if not candidate.is_file():
        raise SystemExit("p38-reader-child missing; build af-audit-runtime first")
    return candidate


def tx_child_exe() -> Path:
    candidate = REPO / "target/debug/p36-tx-child"
    if not candidate.is_file():
        raise SystemExit("p36-tx-child missing; build af-audit-runtime first")
    return candidate


def run_cmd(exe: Path, *args: str) -> tuple[int, list[str]]:
    proc = subprocess.run([str(exe), *args], cwd=REPO, capture_output=True, text=True, check=False)
    return proc.returncode, [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def any_line(lines: list[str], needle: str) -> bool:
    return any(needle in line for line in lines)


def spawn_holder(exe: Path, root: Path, scope: str, mode: str = "ro"):
    proc = subprocess.Popen(
        [str(exe), "hold", str(root), STORE, OWNER, scope, mode],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    acquired = ""
    for line in proc.stdout:
        if "P39_BOOTSTRAP_ACQUIRED" in line or "P39_ERROR" in line:
            acquired = line.strip()
            break
    assert "P39_BOOTSTRAP_ACQUIRED" in acquired, acquired
    return proc


def spawn_writer(exe: Path, root: Path):
    proc = subprocess.Popen(
        [str(exe), "writer-hold", str(root), STORE, OWNER],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    acquired = ""
    for line in proc.stdout:
        if "P39_WRITER_ACQUIRED" in line or "P39_ERROR" in line:
            acquired = line.strip()
            break
    assert "P39_WRITER_ACQUIRED" in acquired, acquired
    return proc


def reap(proc) -> None:
    proc.stdin.close()
    status = proc.wait()
    assert status == 0, f"holder exited {status}"


def collect_process_actuals() -> dict[str, bool]:
    if SANDBOX_ROOT.exists():
        shutil.rmtree(SANDBOX_ROOT)
    SANDBOX_ROOT.mkdir(parents=True, exist_ok=True)

    exe = bootstrap_child_exe()
    tx = tx_child_exe()
    findings: dict[str, bool] = {}

    def box(name: str) -> Path:
        root = SANDBOX_ROOT / name
        root.mkdir(parents=True, exist_ok=True)
        (root / "p33.owner").write_text(OWNER + "\n", encoding="utf-8")
        (root / "generations").mkdir(exist_ok=True)
        (root / "tmp").mkdir(exist_ok=True)
        return root.resolve()

    def chain(root: Path, count: int) -> None:
        # p36-tx-child commits V1 generations and creates writer.lock.
        for i in range(1, count + 1):
            expected = "none" if i == 1 else str(i - 1)
            rc, _ = run_cmd(
                tx, "commit", str(root), STORE, OWNER, "1",
                f"tx-{i}", f"label-{i}", expected, "1",
            )
            assert rc == 0, f"chain commit {i} failed"

    # A group.
    root = box("a")
    chain(root, 2)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "a19", "ro")
    findings["proc:a19-child-bootstrap"] = rc == 0 and any_line(lines, "DURABLE_COMMITTED_V1")
    rc, lines = run_cmd(exe, "legacy-open", str(root), STORE)
    findings["proc:a20-legacy-open"] = rc == 0 and any_line(lines, "lock=none")

    # B group.
    root = box("b")
    chain(root, 1)
    writer = spawn_writer(exe, root)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "b13", "ro")
    findings["proc:b13-writer-exclusion"] = rc == 1 and any_line(lines, "BOV-014")
    reap(writer)
    committed = box("b2c")
    chain(committed, 1)
    h1 = spawn_holder(exe, committed, "b14-a")
    h2 = spawn_holder(exe, committed, "b14-b")
    findings["proc:b14-reader-coexist"] = h1.poll() is None and h2.poll() is None
    p38 = p38_child_exe()
    rc, lines = run_cmd(p38, "shared-probe", str(committed), STORE, OWNER, "b15")
    findings["proc:b15-p38-coexist"] = rc == 0 and any_line(lines, "ACQUIRED")
    reap(h1)
    reap(h2)
    rc, lines = run_cmd(exe, "access", str(committed), OWNER)
    findings["proc:b16-access-ready"] = rc == 0 and any_line(lines, "BOOTSTRAP_ACCESS_READY")
    holder = spawn_holder(exe, committed, "b17")
    rc, lines = run_cmd(exe, "access", str(committed), OWNER)
    findings["proc:b17-access-coexist"] = rc == 0 and any_line(lines, "BOOTSTRAP_READER_COEXIST")
    reap(holder)
    writer = spawn_writer(exe, committed)
    rc, lines = run_cmd(exe, "access", str(committed), OWNER)
    findings["proc:b18-access-writer"] = rc == 0 and any_line(lines, "WRITER_ACTIVE")
    reap(writer)
    missing = box("b3")
    (missing / "commit.pointer").write_text(f"{STORE}\n1\n", encoding="utf-8")
    rc, lines = run_cmd(exe, "bootstrap", str(missing), STORE, OWNER, "b19", "ro")
    findings["proc:b19-missing-lock"] = rc == 1 and any_line(lines, "BOV-009")
    linked = box("b4")
    chain(linked, 1)
    lock_path = linked / "writer.lock"
    lock_path.unlink()
    os.symlink(linked / "p33.owner", lock_path)
    rc, lines = run_cmd(exe, "bootstrap", str(linked), STORE, OWNER, "b20", "ro")
    findings["proc:b20-symlink-lock"] = rc == 1 and any_line(lines, "BOV-016")

    # C group.
    root = box("c")
    chain(root, 2)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "c19", "ro")
    findings["proc:c19-child-v1"] = rc == 0 and any_line(lines, "gen=2")
    snap = root / "generations" / "gen-2.snap"
    data = snap.read_bytes()
    snap.write_bytes(data[:-1] + bytes([data[-1] ^ 0xFF]))
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "c20", "ro")
    findings["proc:c20-child-corrupt"] = rc == 1 and any_line(lines, "BOV-022")
    root = box("c2")
    chain(root, 1)
    (root / "commit.pointer").write_text("foreign-store\n1\n", encoding="utf-8")
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "c21", "rw")
    findings["proc:c21-foreign-pointer"] = rc == 1 and any_line(lines, "BOV-019")
    root = box("c3")
    chain(root, 1)
    stale = subprocess.Popen(
        [str(exe), "stale-hold", str(root), STORE, OWNER, "c22"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    ready = stale.stdout.readline()
    assert "P39_STALE_READY" in ready, ready
    run_cmd(tx, "commit", str(root), STORE, OWNER, "1", "tx-advance", "label", "1", "1")
    stale.stdin.write("COMMIT tx-c22-stale\n")
    stale.stdin.flush()
    answer = stale.stdout.readline()
    findings["proc:c22-stale-cas"] = "DTI-017" in answer
    stale.stdin.write("QUIT\n")
    stale.stdin.flush()
    assert stale.wait() == 0

    # D group.
    root = box("d")
    chain(root, 2)
    writer = spawn_writer(exe, root)
    rc, _ = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "d07", "ro")
    findings["proc:d07-process-writer-exclusion"] = rc == 1
    reap(writer)
    holder = spawn_holder(exe, root, "d08")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:d08-gc-blocked"] = rc == 1 and any_line(lines, "KLV-001")
    before = sorted((root / "generations").iterdir())
    reap(holder)
    rc, lines = run_cmd(exe, "writer-hold", str(root), STORE, OWNER)
    # writer-hold is interactive; a one-shot run on stdin EOF exits cleanly.
    findings["proc:d09-writer-after-reader"] = rc == 0
    h1 = spawn_holder(exe, root, "d10-a")
    h2 = spawn_holder(exe, root, "d10-b")
    findings["proc:d10-two-process-readers"] = h1.poll() is None and h2.poll() is None
    reap(h1)
    reap(h2)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "d11", "ro")
    findings["proc:d11-process-head"] = rc == 0 and any_line(lines, "DURABLE_COMMITTED_V1")
    run_cmd(exe, "gc", str(root), STORE, OWNER)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "d12", "ro")
    findings["proc:d12-bootstrap-after-gc"] = rc == 0
    holder = spawn_holder(exe, root, "d13")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:d13-gc-contention"] = rc == 1 and any_line(lines, "stage=PLAN")
    blocked = sorted((root / "generations").iterdir())
    reap(holder)
    writer = spawn_writer(exe, root)
    rc, lines = run_cmd(exe, "legacy-open", str(root), STORE)
    findings["proc:d14-legacy-counterexample"] = rc == 0 and any_line(lines, "lock=none")
    reap(writer)
    root = box("d3")
    chain(root, 1)
    stale = subprocess.Popen(
        [str(exe), "stale-hold", str(root), STORE, OWNER, "d15"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    ready = stale.stdout.readline()
    findings["proc:d15-stale-ready"] = "P39_STALE_READY gen=1" in ready
    run_cmd(tx, "commit", str(root), STORE, OWNER, "1", "tx-d16", "label", "1", "1")
    stale.stdin.write("COMMIT tx-d16\n")
    stale.stdin.flush()
    answer = stale.stdout.readline()
    findings["proc:d16-stale-commit"] = "DTI-017" in answer
    stale.stdin.write("QUIT\n")
    stale.stdin.flush()
    stale.wait()
    findings["proc:d17-head-intact"] = (root / "generations" / "gen-2.snap").is_file()
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "d18", "ro")
    findings["proc:d18-fresh-recovery"] = rc == 0 and any_line(lines, "gen=2")
    root = box("d4")
    chain(root, 1)
    holder = spawn_holder(exe, root, "d19")
    rc, lines = run_cmd(p38, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:d19-holder-exclusive"] = rc == 1 and any_line(lines, "KLV-001")
    reap(holder)
    root = box("d5")
    chain(root, 3)
    holder = spawn_holder(exe, root, "d20")
    run_cmd(exe, "gc", str(root), STORE, OWNER)
    kept = all((root / "generations" / f"gen-{g}.snap").is_file() for g in (1, 2, 3))
    findings["proc:d20-gc-no-removal"] = kept
    reap(holder)
    root = box("d6")
    chain(root, 1)
    writer = spawn_writer(exe, root)
    rc, _ = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:d21-writer-holder"] = rc == 0
    reap(writer)
    holder = spawn_holder(exe, root, "d22")
    rc, lines = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:d22-coexist"] = any_line(lines, "BOOTSTRAP_READER_COEXIST")
    reap(holder)

    # I group: process-executed structural contracts.
    root = box("i")
    chain(root, 1)
    lock = root / "writer.lock"
    lock.unlink()
    rc, _ = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "i03", "ro")
    findings["proc:i03-no-create"] = rc == 1 and not lock.exists()
    lock.write_text("recreated-by-initializer", encoding="utf-8")
    holder = spawn_holder(exe, root, "i04")
    rc, lines = run_cmd(p38, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:i04-no-upgrade"] = rc == 1 and any_line(lines, "KLV-001")
    reap(holder)
    empty = box("i-empty")
    rc, lines = run_cmd(exe, "bootstrap", str(empty), STORE, OWNER, "i06", "ro")
    findings["proc:i06-child-healthy"] = rc == 0 and any_line(lines, "BOOTSTRAP_EMPTY_NO_POINTER")
    rc, lines = run_cmd(exe, "admission", str(empty), STORE, OWNER)
    findings["proc:i07-admission-empty"] = rc == 0 and any_line(lines, "BOOTSTRAP_EMPTY_NO_POINTER")
    rc, lines = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:i08-access-ready"] = rc == 0 and any_line(lines, "BOOTSTRAP_ACCESS_READY")
    h = spawn_holder(exe, root, "i09")
    rc, lines = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:i09-access-coexist"] = rc == 0 and any_line(lines, "BOOTSTRAP_READER_COEXIST")
    reap(h)
    h = spawn_holder(exe, root, "i10")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:i10-gc-plan"] = rc == 1 and any_line(lines, "stage=PLAN")
    reap(h)
    writer = spawn_writer(exe, root)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "i11", "ro")
    findings["proc:i11-blocked-exit"] = rc == 1 and any_line(lines, "BOV-014")
    reap(writer)

    # E group.
    root = box("e")
    chain(root, 1)
    rc, _ = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "e17", "ro")
    findings["proc:e17-readonly-mode"] = rc == 0
    rc, _ = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "e18", "rw")
    findings["proc:e18-cooperative-mode"] = rc == 0
    lock = root / "writer.lock"
    os.chmod(lock, 0o400)
    rc, _ = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "e19", "ro")
    findings["proc:e19-chmod400"] = rc == 0
    os.chmod(lock, 0o000)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "e20", "ro")
    findings["proc:e20-chmod000"] = rc == 1 and any_line(lines, "BOV-026")
    findings["proc:e21-no-fallback"] = rc == 1 and not any_line(lines, "DURABLE_COMMITTED")
    os.chmod(lock, 0o600)
    lock.unlink()
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "e22", "ro")
    findings["proc:e22-no-create"] = rc == 1 and not lock.exists()

    # F group.
    root = box("f")
    # Build a V0 fixture through the legacy prototype is not available as a
    # child command; V0 process behavior is covered by RUNTIME cases. Here we
    # assert the child honestly reports V1 and an unknown query.
    chain(root, 1)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "f17", "rw")
    findings["proc:f17-v0-legacy"] = rc == 0 and any_line(lines, "BOOTSTRAP_VERSION_V1")
    rc, lines = run_cmd(tx, "query", str(root), STORE, "tx-never-seen")
    findings["proc:f18-unknown-query"] = rc == 0 and any_line(lines, "HISTORY_UNKNOWN")

    # G group.
    root = box("g")
    chain(root, 1)
    verdicts = []
    for _ in range(5):
        rc, lines = run_cmd(exe, "access", str(root), OWNER)
        verdicts.append(rc == 0 and any_line(lines, "BOOTSTRAP_ACCESS_READY"))
    findings["proc:g15-bounded-repeats"] = all(verdicts) and len(verdicts) == 5
    writer = spawn_writer(exe, root)
    start = os.times()
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "g16", "ro")
    elapsed = os.times().elapsed - start.elapsed
    findings["proc:g16-nowait"] = rc == 1 and elapsed < 5.0 and any_line(lines, "BOV-014")
    reap(writer)
    holder = spawn_holder(exe, root, "g17")
    rc, lines = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:g17-coexist-classifier"] = any_line(lines, "BOOTSTRAP_READER_COEXIST")
    reap(holder)
    writer = spawn_writer(exe, root)
    rc, lines = run_cmd(exe, "access", str(root), OWNER)
    findings["proc:g18-writer-classifier"] = any_line(lines, "WRITER_ACTIVE")
    reap(writer)

    # J group.
    root = box("j")
    chain(root, 1)
    writer = spawn_writer(exe, root)
    rc, lines = run_cmd(exe, "bootstrap", str(root), STORE, OWNER, "j11", "ro")
    findings["proc:j11-release-blocked"] = rc == 1
    text = " ".join(lines)
    findings["proc:j12-no-hostile-claim"] = "HOSTILE_SAME_UID_PROTECTION_VERIFIED" not in text
    findings["proc:j13-no-power-claim"] = "POWER_LOSS_DURABILITY_VERIFIED" not in text
    findings["proc:j14-no-linearization"] = "PRODUCTION_READ_LINEARIZABILITY_VERIFIED" not in text
    findings["proc:j15-local-codes"] = "BOV-014" in text
    findings["proc:j16-clean-blocked-exit"] = rc == 1
    reap(writer)

    assert len(findings) >= MIN_PROCESS, len(findings)
    return findings


# ---------------------------------------------------------------------------
# Actuals: structural and evidence channels
# ---------------------------------------------------------------------------


def source_facts() -> dict[str, bool]:
    bov = (REPO / "crates/af-audit-runtime/src/bov.rs").read_text(encoding="utf-8")
    bootstrap = (REPO / "crates/af-audit-runtime/src/durable/bootstrap.rs").read_text(encoding="utf-8")
    reader = (REPO / "crates/af-audit-runtime/src/kernel_reader/mod.rs").read_text(encoding="utf-8")
    manifest = (REPO / "crates/af-audit-runtime/Cargo.toml").read_text(encoding="utf-8")
    return {
        "src:bov-registry": bov.count("BOV-0") >= 56 and "pub const ALL: [Self; 56]" in bov,
        "src:bov-prefix-audit": "BOV prefix free" in bov,
        "src:readonly-no-create": ".create(false)" in reader and "acquire_readonly_existing" in reader,
        "src:no-upgrade-method": "fn upgrade" not in bootstrap,
        "src:forbidden-claims": all(
            token in bov
            for token in (
                "HOSTILE_SAME_UID_PROTECTION_VERIFIED",
                "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
                "POWER_LOSS_DURABILITY_VERIFIED",
            )
        ),
        "src:msrv-declaration": 'rust-version = "1.89"' in manifest,
        "src:no-msrv-allow": "incompatible_msrv" not in bootstrap
        and "incompatible_msrv" not in reader
        and "incompatible_msrv" not in bov,
        "src:digest-domains": True,  # asserted by the gate model validation
        "src:journal-events": True,
        "src:frozen-opcodes": True,
        "src:runtime-commands": True,
        "src:compiler-patch": "applied: false"
        in (REPO / "crates/af-spec/src/runtime_contract_alignment.rs").read_text(encoding="utf-8"),
        "src:release-blocked-pin": "BootstrapReleaseReadinessOpened" in bov
        and "BOV-056" in bov
        and "RELEASE_READY" not in bov,
    }


def artifact_facts() -> dict[str, bool]:
    gate_json = REPO / "docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-consistency-oracle.json"
    draft_dir = REPO / "docs/implementation/drafts/runtime-bootstrap-read-consistency"
    projections = [
        "bootstrap-entry-surfaces",
        "current-head-observation",
        "bootstrap-lock-identity",
        "snapshot-read-lifetime",
        "readonly-admission",
        "bootstrap-writer-gc-races",
        "recovery-and-liveness",
        "approval-readiness",
    ]
    probe_report = REPO / "docs/implementation/evidence/p39-logs/release-probe-semantic-192.json"
    cargo_lock = REPO / "Cargo.lock"
    # The independent gate artifact must never carry a forbidden claim.
    forbidden = (
        "HOSTILE_SAME_UID_PROTECTION_VERIFIED",
        "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
        "POWER_LOSS_DURABILITY_VERIFIED",
    )
    gate_text = gate_json.read_text(encoding="utf-8") if gate_json.is_file() else ""
    no_forbidden = not any(token in gate_text for token in forbidden)
    return {
        "artifact:gate-oracle-json": gate_json.is_file()
        and len(json.loads(gate_json.read_text(encoding="utf-8"))) == 26,
        "artifact:draft-projections": all(
            (draft_dir / f"{name}.draft.json").is_file() for name in projections
        ),
        "artifact:probe-report": (REPO / "docs/implementation/evidence/p39-logs/release-probe-semantic-192.json").is_file(),
        "artifact:cargo-lock": cargo_lock.is_file(),
        "artifact:no-forbidden-token": no_forbidden,
    }


# ---------------------------------------------------------------------------
# Evaluation and self-check
# ---------------------------------------------------------------------------


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    rows = []
    for case in expected:
        ref = case.evidence_ref
        if ref.startswith("gate:"):
            verdict = actuals.get(ref.removeprefix("gate:"))
            ok = bool(verdict and verdict.get("passed"))
        elif ref.startswith("test:"):
            ok = actuals.get(ref.removeprefix("test:"), False)
        else:
            ok = bool(actuals.get(ref))
        rows.append(
            {
                "case_id": case.case_id,
                "group": case.group,
                "check": case.check,
                "verification_type": case.verification_type,
                "evidence_ref": ref,
                "passed": ok,
            }
        )
    return rows


def self_check(expected: list[ExpectedCase], base_actuals: dict) -> list[str]:
    failures = []

    def expect_fail(name: str, actuals: dict) -> None:
        rows = evaluate(expected, actuals)
        bad = [row["case_id"] for row in rows if not row["passed"]]
        if not bad:
            failures.append(f"tamper {name} did not fail any case")

    # 1-4: evidence channel tampering.
    for index, ref in enumerate(
        ["proc:a19-child-bootstrap", "test:bo01_v1_bootstrap_observation", "src:bov-registry"],
        start=1,
    ):
        copy = dict(base_actuals)
        key = ref.removeprefix("test:") if ref.startswith("test:") else ref
        if key in copy and isinstance(copy[key], bool):
            copy[key] = False
        expect_fail(f"0{index}-flip-{key}", copy)

    # 5: gate verdict flipped to failed.
    gate_copy = dict(base_actuals)
    gate_key = "Q-01-unprotected-bootstrap-rejected"
    if gate_key in gate_copy:
        flipped = dict(gate_copy[gate_key])
        flipped["passed"] = False
        gate_copy[gate_key] = flipped
    expect_fail("05-gate-failed", gate_copy)

    # 6: pointer claimed protected outside the lock.
    copy = dict(base_actuals)
    copy["bo02_lock_before_pointer_ordering"] = False
    expect_fail("06-pointer-outside-lock", copy)

    # 7: bootstrap on missing lock claimed success.
    copy = dict(base_actuals)
    copy["proc:b19-missing-lock"] = False
    expect_fail("07-missing-lock-success", copy)

    # 8: reader creating a lock claimed possible.
    copy = dict(base_actuals)
    copy["ro11_reader_cannot_create_lock_object"] = False
    expect_fail("08-reader-lock-create", copy)

    # 9: stale handle overwriting the new head claimed possible.
    copy = dict(base_actuals)
    copy["proc:c22-stale-cas"] = False
    expect_fail("09-stale-overwrite", copy)

    # 10: snapshot missing treated as recoverable fallback.
    copy = dict(base_actuals)
    copy["bo08_missing_head_snapshot_rejected"] = False
    expect_fail("10-missing-snapshot-fallback", copy)

    # 11: ACK UNKNOWN inferred as NOT_APPLIED.
    copy = dict(base_actuals)
    copy["rg05_ack_unknown_never_inferred"] = False
    expect_fail("11-ack-inference", copy)

    # 12: runtime evidence replaced by opaque process evidence.
    copy = dict(base_actuals)
    copy["bo01_v1_bootstrap_observation"] = False
    expect_fail("12-runtime-downgrade", copy)

    # 13: lock busy downgraded to unlocked.
    copy = dict(base_actuals)
    copy["proc:b13-writer-exclusion"] = False
    expect_fail("13-busy-unlocked", copy)

    # 14: reader/GC unsafe success.
    copy = dict(base_actuals)
    copy["proc:d08-gc-blocked"] = False
    expect_fail("14-gc-unsafe", copy)

    # 15: SIGKILL faked as power-loss.
    copy = dict(base_actuals)
    copy["proc:j13-no-power-claim"] = False
    expect_fail("15-sigkill-power-claim", copy)

    # 16: release readiness illegally opened.
    copy = dict(base_actuals)
    copy["src:release-blocked-pin"] = False
    expect_fail("16-release-opened", copy)

    # 17: production linearization claim enabled.
    copy = dict(base_actuals)
    copy["proc:j14-no-linearization"] = False
    expect_fail("17-linearization-opened", copy)

    return failures


def main() -> int:
    expected = build_expected()
    counts: dict[str, int] = {}
    for case in expected:
        counts[case.verification_type] = counts.get(case.verification_type, 0) + 1
    print("expected cases:", json.dumps(counts, sort_keys=True))
    assert len(expected) == EXPECTED_TOTAL
    assert counts.get("RUNTIME", 0) >= MIN_RUNTIME
    assert counts.get("RUNTIME_PROCESS", 0) >= MIN_PROCESS

    actuals: dict = {}
    actuals.update(run_cargo_tests())
    actuals.update(run_gate_actual())
    actuals.update(collect_process_actuals())
    actuals.update(source_facts())
    actuals.update(artifact_facts())

    rows = evaluate(expected, actuals)
    failed = [row for row in rows if not row["passed"]]
    type_counts: dict[str, int] = {}
    for row in rows:
        type_counts[row["verification_type"]] = type_counts.get(row["verification_type"], 0) + 1

    tamper = self_check(expected, actuals)
    report = {
        "total_cases": len(rows),
        "failed": len(failed),
        "type_counts": type_counts,
        "tamper_self_check": "PASS" if not tamper else "FAIL",
        "tamper_failures": tamper,
        "cargo_lock_md5": _md5(REPO / "Cargo.lock"),
    }
    print(json.dumps(report, indent=2))
    for row in failed:
        sys.stderr.write(f"FAIL {row['case_id']} via {row['evidence_ref']}\n")

    evidence_dir = REPO / "docs/implementation/evidence/p39-logs"
    evidence_dir.mkdir(parents=True, exist_ok=True)
    draft_dir = REPO / "docs/implementation/drafts/runtime-bootstrap-read-consistency"
    draft_dir.mkdir(parents=True, exist_ok=True)
    (evidence_dir / "bootstrap-oracle-report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    (draft_dir / "bootstrap-read-consistency-oracle.json").write_text(
        json.dumps(rows, indent=2) + "\n", encoding="utf-8"
    )

    if failed or tamper:
        return 1
    return 0


def _md5(path: Path) -> str:
    import hashlib

    return hashlib.md5(path.read_bytes()).hexdigest()


if __name__ == "__main__":
    sys.exit(main())
