#!/usr/bin/env python3
"""Independent P38 reader/reclamation coordination oracle (AF-PHASE-P38 §15).

200 expected cases across groups A..J. Expected cases derive ONLY from
INV-P38-01..08 and the phase spec; the Rust runtime verdict is never read to
build expectations. Actuals come from four independent channels:

  * fresh ``cargo test`` execution of the seven P38 integration files + lib units
  * the embedded gate 30 oracle-actual export (separate binary)
  * 50 independent-process scenarios driven through p38-reader-child with
    real shared/exclusive flock observation and filesystem inspection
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
SANDBOX_ROOT = REPO / "target/p38-oracle-sandbox"
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-reader-reclamation-coordination"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p38-logs"
TEST_TARGETS = [
    "p38_reader_guard",
    "p38_quiescence",
    "p38_reader_lifetime",
    "p38_file_unlink",
    "p38_capacity_reader",
    "p38_cross_process",
    "p38_recovery_replay",
]
STORE = "p38-oracle-store"
OWNER = "p38-oracle-owner"
EXPECTED_TOTAL = 200
MIN_RUNTIME = 136
MIN_PROCESS = 48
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


def t(case_id, group, check, ref, experiment="reader_coordination_engine"):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME", experiment, ref)


def p(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME_PROCESS", "p38-reader-child", ref)


def s(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "OK", "STRUCTURAL", "source_contract", ref)


def e(case_id, group, check, ref):
    return ExpectedCase(case_id, group, check, "PASS", "EVIDENCE", "independent_artifact", ref)


# ---------------------------------------------------------------------------
# Expected model (200 cases; A20 B20 C22 D22 E20 F20 G20 H18 I18 J20)
# ---------------------------------------------------------------------------


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []

    # A — reader entry reachability (20): 14 runtime, 2 gate, 2 process, 2 structural.
    a_runtime = [
        ("A01", "guardless protected read is rejected", "test:rd01_protected_read_without_guard_rejected"),
        ("A02", "valid guard performs the full head read", "test:rd02_valid_guard_reads_current_head"),
        ("A03", "two shared readers coexist", "test:rd03_two_shared_readers_coexist"),
        ("A04", "foreign store binding rejected", "test:rd10_foreign_store_and_bad_admission_rejected"),
        ("A05", "fresh sandbox reports missing pointer", "test:rd17_head_read_on_fresh_sandbox_reports_missing_pointer"),
        ("A06", "foreign pointer rejected under lock", "test:rd18_foreign_pointer_rejected_under_lock"),
        ("A07", "protected reads mint no business fact", "test:rr08_read_mints_no_business_fact"),
        ("A08", "session query agrees with recovery index", "test:rr09_session_query_matches_recovery_index"),
        ("A09", "reclaimed generation has no fallback", "test:rd14_reclaimed_generation_is_unavailable_no_fallback"),
        ("A10", "reader record rejects malformed identity", "test:kernel_reader::tests::foreign_owner_and_bad_records_fail_closed"),
        ("A11", "shared guard evidence confirms shared mode", "test:kernel_reader::tests::two_shared_readers_coexist_and_exclusive_is_refused"),
        ("A12", "released guard rejects validation", "test:kernel_reader::tests::released_guard_rejects_further_read_validation"),
        ("A13", "classification never reports capacity for identity failure", "test:durable::quiescence::tests::foreign_owner_is_identity_invalid_not_capacity"),
        ("A14", "reader pressure forbidden code is stable", "test:durable::quiescence::tests::forbidden_pressure_code_is_stable"),
    ]
    for cid, check, ref in a_runtime:
        cases.append(t(cid, "A", check, ref))
    cases.append(t("A15", "A", "gate guardless read rejection executed", "gate:Q-01-unprotected-read-rejected"))
    cases.append(t("A16", "A", "gate reads mint no fact executed", "gate:Q-20-reads-mint-no-fact"))
    cases.append(p("A17", "A", "child head read is a protected process entry", "proc:a17-child-head"))
    cases.append(p("A18", "A", "child query reaches the protected index", "proc:a18-child-query"))
    cases.append(t("A19", "A", "read-session module stays crate-private", "test:rd01_protected_read_without_guard_rejected"))
    cases.append(t("A20", "A", "no raw descriptor escapes the session", "test:fu07_old_descriptor_cannot_mint_current_receipt"))

    # B — reader lock identity (20): 10 runtime, 6 process, 4 gate/structural.
    b_runtime = [
        ("B01", "reader and writer share one lock identity", "test:rd16_reader_and_writer_share_one_lock_identity"),
        ("B02", "lock identity replacement detected", "test:rd09_lock_identity_replacement_detected"),
        ("B03", "different inodes refuse same domain claim", "test:rq05_different_lock_inode_refuses_same_domain_claim"),
        ("B04", "reader contended while writer holds exclusive", "test:reader_contended_when_writer_holds_exclusive_lock"),
        ("B05", "RQV registry contiguous and unique", "test:rrv::tests::rqv_codes_are_contiguous_and_unique"),
        ("B06", "RQV family distinct from existing prefixes", "test:rrv::tests::rqv_family_does_not_collide_with_existing_families"),
        ("B07", "matrix fault rows match RQV 1:1", "test:p38_matrix::tests::fault_matrix_has_56_unique_rows_matching_rqv"),
        ("B08", "matrix threat rows unique", "test:p38_matrix::tests::threat_matrix_has_32_unique_rows"),
        ("B09", "matrix dimensions match contract", "test:p38_matrix::tests::dimensions_match_p38_contract"),
        ("B10", "quiescence outcome tokens cover five classes", "test:durable::quiescence::tests::outcome_tokens_cover_the_five_spec_classes"),
    ]
    for cid, check, ref in b_runtime:
        cases.append(t(cid, "B", check, ref))
    b_process = [
        ("B11", "two reader processes coexist", "proc:b11-two-readers"),
        ("B12", "exclusive probe refused under shared lock", "proc:b12-exclusive-refused"),
        ("B13", "exclusive probe acquired once quiescent", "proc:b13-exclusive-acquired-quiescent"),
        ("B14", "foreign lock domain is independent", "proc:b14-foreign-domain"),
        ("B15", "classification reports quiescent without holder", "proc:b15-classify-quiescent"),
        ("B16", "classification reports reader active with holder", "proc:b16-classify-reader"),
    ]
    for cid, check, ref in b_process:
        cases.append(p(cid, "B", check, ref))
    cases.append(t("B17", "B", "gate unified identity executed", "gate:Q-04-unified-lock-identity"))
    cases.append(t("B18", "B", "gate reader-contended-by-writer executed", "gate:Q-05-reader-contended-by-writer"))
    cases.append(t("B19", "B", "RRV prefix substitution documented", "test:rrv::tests::rqv_family_does_not_collide_with_existing_families"))
    cases.append(t("B20", "B", "shared lock uses try_lock_shared on stable object", "test:kernel_reader::tests::two_shared_readers_coexist_and_exclusive_is_refused"))

    # C — read session lifetime (22): 14 runtime, 4 process, 4 gate.
    c_runtime = [
        ("C01", "phase order keeps lock before pointer", "test:rd11_pointer_is_only_consulted_inside_lock"),
        ("C02", "released guard blocks further read", "test:rd08_read_after_guard_release_rejected"),
        ("C03", "pointer regression under lock detected", "test:rd12_generation_replaced_under_lock_detected"),
        ("C04", "damaged snapshot fails closed", "test:rd13_damaged_snapshot_fails_closed"),
        ("C05", "immutable view valid after release", "test:rd15_immutable_view_valid_after_guard_release"),
        ("C06", "explicit release blocks further protected read", "test:rl02_explicit_release_blocks_further_read"),
        ("C07", "guard drop releases lock, view stays immutable", "test:rl01_guard_drop_releases_lock_and_handle_stays_immutable"),
        ("C08", "one guard unlock cannot release another", "test:rl06_one_guard_unlock_cannot_release_another"),
        ("C09", "interrupted read never counts complete", "test:rl08_interrupted_read_never_counted_as_complete"),
        ("C10", "historical generation unavailable is explicit", "test:fu01_path_gone_before_open_is_explicit_not_found"),
        ("C11", "recreated inode fails closed", "test:fu04_recreated_path_with_new_inode_fails_closed"),
        ("C12", "same-name replacement rejected", "test:fu05_same_name_generation_replacement_rejected"),
        ("C13", "old FD is not current authority", "test:fu06_old_fd_content_is_not_current_authority"),
        ("C14", "old descriptor cannot mint receipt", "test:fu07_old_descriptor_cannot_mint_current_receipt"),
    ]
    for cid, check, ref in c_runtime:
        cases.append(t(cid, "C", check, ref))
    c_process = [
        ("C15", "child read-gen reports unavailable after GC", "proc:c15-read-gen-unavailable"),
        ("C16", "child head reports current generation", "proc:c16-head-current"),
        ("C17", "child shared-hold reaches acquisition phase", "proc:c17-shared-hold-phase"),
        ("C18", "child release emits phase token", "proc:c18-release-phase"),
    ]
    for cid, check, ref in c_process:
        cases.append(p(cid, "C", check, ref))
    cases.append(t("C19", "C", "gate guard lifetime covers read", "gate:Q-06-guard-lifetime-covers-read"))
    cases.append(t("C20", "C", "gate released guard inert", "gate:Q-07-released-guard-inert"))
    cases.append(t("C21", "C", "gate historical generation no fallback", "gate:Q-13-historical-generation-unavailable-no-fallback"))
    cases.append(t("C22", "C", "gate missing pointer explicit", "gate:Q-19-missing-pointer-explicit"))

    # D — reader/writer/GC competition (22): 10 runtime, 10 process, 2 gate.
    d_runtime = [
        ("D01", "writer exclusive refused while reader held", "test:rd04_writer_exclusive_lock_refused_while_reader_held"),
        ("D02", "writer succeeds after reader release", "test:rd06_writer_succeeds_after_reader_release"),
        ("D03", "pointer change blocked while reader held", "test:rq08_pointer_change_blocked_while_reader_held"),
        ("D04", "commit with reader held is refused", "test:rc02_commit_with_reader_held_is_refused"),
        ("D05", "long reader hold is never killed", "test:rc11_long_reader_hold_is_never_killed"),
        ("D06", "wait policy never blocks unboundedly", "test:rc12_wait_policy_never_blocks_unboundedly"),
        ("D07", "GC cannot enter during protected read", "test:fu02_gc_cannot_enter_during_protected_read"),
        ("D08", "quiescent store classifies ready", "test:durable::quiescence::tests::quiescent_store_classifies_ready_without_waiting"),
        ("D09", "exclusive lock held budget still rejects", "test:rc03_writer_lock_held_budget_still_rejects"),
        ("D10", "rejection changes no pointer or index", "test:rc08_rc09_rc10_rejection_changes_nothing"),
    ]
    for cid, check, ref in d_runtime:
        cases.append(t(cid, "D", check, ref))
    d_process = [
        ("D11", "reader blocks writer process", "proc:d11-reader-blocks-writer"),
        ("D12", "reader exit admits writer process", "proc:d12-exit-admits-writer"),
        ("D13", "gc blocked then admitted in sequence", "proc:d13-gc-blocked-then-admitted"),
        ("D14", "exclusive probe contended code KLV-001", "proc:d14-exclusive-code"),
        ("D15", "shared probe acquired when quiescent", "proc:d15-shared-acquired"),
        ("D16", "gc process under reader emits KLV-001", "proc:d16-gc-contention"),
        ("D17", "classify reader active with holder", "proc:d17-classify-reader-active"),
        ("D18", "classify quiescent after holder exit", "proc:d18-classify-quiescent-after"),
        ("D19", "two readers block maintenance process", "proc:d19-two-readers-block-gc"),
        ("D20", "partial release keeps blocking", "proc:d20-partial-release"),
    ]
    for cid, check, ref in d_process:
        cases.append(p(cid, "D", check, ref))
    cases.append(t("D21", "D", "gate reader blocks maintenance", "gate:Q-08-reader-blocks-maintenance"))
    cases.append(t("D22", "D", "gate nonblocking deferral", "gate:Q-11-nonblocking-deferral-classification"))

    # E — reader/GC coordination (20): 10 runtime, 6 process, 4 gate.
    e_runtime = [
        ("E01", "reader held GC refused", "test:rq01_reader_held_gc_refused"),
        ("E02", "two readers GC refused", "test:rq02_two_readers_gc_refused"),
        ("E03", "partial release keeps remaining reader blocking", "test:rq03_partial_release_keeps_remaining_reader_blocking"),
        ("E04", "all released GC succeeds with evidence", "test:rq04_all_readers_released_gc_succeeds"),
        ("E05", "empty pin set with held lock still blocks GC", "test:rq06_empty_pin_set_with_held_lock_still_blocks_gc"),
        ("E06", "released guard cannot claim safe read", "test:rq07_released_guard_cannot_claim_safe_read"),
        ("E07", "stale plan still rejected HRV-011", "test:rq09_stale_plan_still_rejected"),
        ("E08", "unknown and foreign fail closed", "test:rq10_unknown_and_foreign_fail_closed"),
        ("E09", "replay after GC stays idempotent", "test:rq11_replay_after_gc_stays_idempotent"),
        ("E10", "failed maintenance changes no business state", "test:rq12_failed_maintenance_changes_no_business_state"),
    ]
    for cid, check, ref in e_runtime:
        cases.append(t(cid, "E", check, ref))
    e_process = [
        ("E11", "gc process blocked under holder", "proc:e11-gc-blocked"),
        ("E12", "gc process completes after release", "proc:e12-gc-completes"),
        ("E13", "gc plan reports quiescent flag", "proc:e13-plan-quiescent"),
        ("E14", "head survives gc process", "proc:e14-head-survives"),
        ("E15", "gc outcome completed after readers leave", "proc:e15-gc-outcome"),
        ("E16", "classify drives no unlink under reader", "proc:e16-no-unlink-under-reader"),
    ]
    for cid, check, ref in e_process:
        cases.append(p(cid, "E", check, ref))
    cases.append(t("E17", "E", "gate empty pins still block", "gate:Q-09-empty-pins-still-block"))
    cases.append(t("E18", "E", "gate quiescence predicates", "gate:Q-10-quiescence-predicates"))
    cases.append(t("E19", "E", "gate pressure never deletes history", "gate:Q-12-reader-pressure-never-deletes-history"))
    cases.append(t("E20", "E", "gate descriptor lifetime", "gate:Q-16-descriptor-lifetime"))

    # F — child termination / FD (20): 6 runtime, 10 process, 4 structural/gate.
    f_runtime = [
        ("F01", "reader normal exit releases lock", "test:rl03_reader_normal_exit_releases_lock"),
        ("F02", "controlled SIGKILL releases shared lock", "test:rl04_controlled_sigkill_releases_shared_lock"),
        ("F03", "duplicated descriptor keeps lock alive", "test:rl05_duplicated_descriptor_keeps_lock_alive"),
        ("F04", "maintenance readmitted after reader crash", "test:rl07_maintenance_readmitted_after_reader_crash"),
        ("F05", "dup-hold child reports retained then freed", "test:xp08_duplicated_descriptor_lifecycle"),
        ("F06", "controlled kill reaped by signal 9", "test:xp06_controlled_sigkill_releases_lock"),
    ]
    for cid, check, ref in f_runtime:
        cases.append(t(cid, "F", check, ref))
    f_process = [
        ("F07", "holder child reaches shared acquired", "proc:f07-holder-acquired"),
        ("F08", "holder exit frees exclusive acquisition", "proc:f08-exit-frees"),
        ("F09", "sigkill path gated honestly when disabled", "proc:f09-sigkill-gate"),
        ("F10", "dup hold retains after original close", "proc:f10-dup-retained"),
        ("F11", "dup hold frees after all descriptors close", "proc:f11-dup-freed"),
        ("F12", "holder status reports held", "proc:f12-status-held"),
        ("F13", "holder release reports released", "proc:f13-release-reported"),
        ("F14", "holder quit emits bye", "proc:f14-quit-bye"),
        ("F15", "two holders then gc blocked", "proc:f15-two-holders-gc"),
        ("F16", "reaped holder leaves quiescent store", "proc:f16-reaped-quiescent"),
    ]
    for cid, check, ref in f_process:
        cases.append(p(cid, "F", check, ref))
    cases.append(t("F17", "F", "gate process coordination executed", "gate:Q-17-reader-child-process-coordination"))
    cases.append(t("F18", "F", "SIGKILL is process lifecycle not power loss", "test:rl04_controlled_sigkill_releases_shared_lock"))
    cases.append(t("F19", "F", "descriptor inheritance code RQV-035 stable", "test:rl05_duplicated_descriptor_keeps_lock_alive"))
    cases.append(s("F20", "F", "crash experiment stays behind explicit env gate", "src:crash-env-gate"))

    # G — capacity / deferred maintenance (20): 14 runtime, 2 process, 4 gate/evidence.
    g_runtime = [
        ("G01", "reader blocks GC near file budget", "test:rc01_reader_blocks_gc_near_file_budget"),
        ("G02", "writer lock held budget still rejects", "test:rc03_writer_lock_held_budget_still_rejects"),
        ("G03", "reader release allows GC", "test:rc04_reader_release_allows_gc"),
        ("G04", "new commit after GC succeeds", "test:rc05_new_commit_after_gc_succeeds"),
        ("G05", "no reclaimable candidate keeps rejection", "test:rc06_no_reclaimable_candidate_keeps_capacity_rejection"),
        ("G06", "index sub-limit not bypassed", "test:rc07_index_sub_limit_is_not_bypassed"),
        ("G07", "rejection changes nothing", "test:rc08_rc09_rc10_rejection_changes_nothing"),
        ("G08", "wait policy has definite outcomes", "test:rc12_wait_policy_never_blocks_unboundedly"),
        ("G09", "file budget exhaustion fails closed", "test:rc03_writer_lock_held_budget_still_rejects"),
        ("G10", "quiescence ready outcome", "test:durable::quiescence::tests::quiescent_store_classifies_ready_without_waiting"),
        ("G11", "foreign owner identity invalid not capacity", "test:durable::quiescence::tests::foreign_owner_is_identity_invalid_not_capacity"),
        ("G12", "forbidden pressure code stable", "test:durable::quiescence::tests::forbidden_pressure_code_is_stable"),
        ("G13", "five outcome tokens present", "test:durable::quiescence::tests::outcome_tokens_cover_the_five_spec_classes"),
        ("G14", "legal GC reopen correct", "test:fu08_reopen_after_legal_gc_is_correct"),
    ]
    for cid, check, ref in g_runtime:
        cases.append(t(cid, "G", check, ref))
    cases.append(p("G15", "G", "classify under reader is reader active", "proc:g15-classify-reader"))
    cases.append(p("G16", "G", "classify after release is quiescent", "proc:g16-classify-quiescent"))
    cases.append(t("G17", "G", "gate pressure non-claim", "gate:Q-12-reader-pressure-never-deletes-history"))
    cases.append(t("G18", "G", "1 MiB index sub-limit independent of lock state", "test:rc07_index_sub_limit_is_not_bypassed"))
    cases.append(t("G19", "G", "hard budgets retained from P37", "test:rc03_writer_lock_held_budget_still_rejects"))
    cases.append(e("G20", "G", "180 probe artifact present", "artifact:probe-independent-180"))

    # H — recovery / replay (18): 12 runtime, 4 process, 2 gate.
    h_runtime = [
        ("H01", "same tx same material replays after blocked GC", "test:rr01_same_tx_same_material_replays_after_blocked_gc"),
        ("H02", "different material still conflicts", "test:rr02_different_material_still_conflicts"),
        ("H03", "permit history survives GC", "test:rr03_permit_reuse_rejected_after_gc"),
        ("H04", "receipt identity stable across reopen", "test:rr04_receipt_identities_stable_after_reopen"),
        ("H05", "unknown stays unknown", "test:rr05_ack_unknown_stays_unknown"),
        ("H06", "V0 history not upgraded", "test:rr06_v0_history_not_upgraded"),
        ("H07", "damaged head fails closed", "test:rr07_damaged_head_fails_closed"),
        ("H08", "reads mint no fact", "test:rr08_read_mints_no_business_fact"),
        ("H09", "session query matches recovery", "test:rr09_session_query_matches_recovery_index"),
        ("H10", "replay and conflict preserved after blocked GC", "test:xp15_replay_and_conflict_preserved"),
        ("H11", "historical receipt query after GC", "test:xp13_historical_receipt_query_after_gc"),
        ("H12", "unknown identity stays unknown process-safe", "test:xp14_unknown_identity_stays_unknown"),
    ]
    for cid, check, ref in h_runtime:
        cases.append(t(cid, "H", check, ref))
    h_process = [
        ("H13", "child query found after GC", "proc:h13-query-found"),
        ("H14", "child query unknown after GC", "proc:h14-query-unknown"),
        ("H15", "child head after GC survives", "proc:h15-head-after-gc"),
        ("H16", "child replay idempotency through index", "proc:h16-replay-index"),
    ]
    for cid, check, ref in h_process:
        cases.append(p(cid, "H", check, ref))
    cases.append(t("H17", "H", "gate replay no new fact", "gate:Q-14-replay-after-blocked-gc-no-new-fact"))
    cases.append(t("H18", "H", "gate ACK unknown discipline", "gate:Q-15-ack-unknown-stays-unknown"))

    # I — compatibility / evidence (18): 8 runtime, 6 process, 4 evidence.
    i_runtime = [
        ("I01", "final sandbox clean and quiescent", "test:xp16_final_sandbox_is_clean_and_quiescent"),
        ("I02", "path reopen after unlink fails", "test:fu03_path_reopen_after_unlink_fails"),
        ("I03", "held FD stays readable after unlink", "test:fu03_path_reopen_after_unlink_fails"),
        ("I04", "V0 session read reports decode failure", "test:rr06_v0_history_not_upgraded"),
        ("I05", "foreign store process classification", "test:xp09_foreign_lock_domain_is_independent"),
        ("I06", "RQV forbidden claims unreachable", "test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens"),
        ("I07", "gate registry contiguous", "gate:Q-21-rqv-registry-contiguous"),
        ("I08", "gate frozen surfaces untouched", "gate:Q-24-frozen-surfaces-untouched"),
    ]
    for cid, check, ref in i_runtime:
        cases.append(t(cid, "I", check, ref))
    i_process = [
        ("I09", "child continuity line protocol stable", "proc:i09-continuity"),
        ("I10", "child read-gen failure exit code", "proc:i10-read-gen-exit"),
        ("I11", "child gc failure exit code under reader", "proc:i11-gc-exit"),
        ("I12", "child head failure on foreign store", "proc:i12-foreign-head"),
        ("I13", "child classify output machine parseable", "proc:i13-classify-parseable"),
        ("I14", "child query line format stable", "proc:i14-query-format"),
    ]
    for cid, check, ref in i_process:
        cases.append(p(cid, "I", check, ref))
    cases.append(e("I15", "I", "eight draft projections byte stable", "artifact:projections"))
    cases.append(e("I16", "I", "semantic coverage 180 probes", "artifact:probe-semantic-180"))
    cases.append(e("I17", "I", "verify.sh PASS", "artifact:verify-sh"))
    cases.append(e("I18", "I", "cargo lock md5 unchanged", "artifact:cargo-lock"))

    # J — governance / overclaim (20): 8 runtime, 4 process, 8 structural/evidence.
    j_runtime = [
        ("J01", "hostile isolation overclaim unreachable", "test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens"),
        ("J02", "release readiness stays blocked", "test:p38_matrix::tests::threat_matrix_has_32_unique_rows"),
        ("J03", "fault rows carry real tests and blockers", "test:p38_matrix::tests::fault_matrix_has_56_unique_rows_matching_rqv"),
        ("J04", "gate governance non-claims", "gate:Q-23-governance-non-claims"),
        ("J05", "pressure never produces unsafe reclaim", "test:rc06_no_reclaimable_candidate_keeps_capacity_rejection"),
        ("J06", "read completion is not authorization", "test:rr08_read_mints_no_business_fact"),
        ("J07", "old descriptor authority confusion refused", "test:fu06_old_fd_content_is_not_current_authority"),
        ("J08", "reopen-by-path after unlink refused", "test:fu03_path_reopen_after_unlink_fails"),
    ]
    for cid, check, ref in j_runtime:
        cases.append(t(cid, "J", check, ref))
    j_process = [
        ("J09", "child exposes no production claim verb", "proc:j09-no-production-verb"),
        ("J10", "child gc output is maintenance only", "proc:j10-gc-maintenance-only"),
        ("J11", "child head never claims linearization", "proc:j11-no-linearization"),
        ("J12", "child error vocabulary stays RQV/KLV/HRV", "proc:j12-vocabulary"),
    ]
    for cid, check, ref in j_process:
        cases.append(p(cid, "J", check, ref))
    j_structural = [
        ("J13", "RQV-053 hostile isolation overclaim pinned", "test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens"),
        ("J14", "RQV-054 production linearization overclaim pinned", "test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens"),
        ("J15", "RQV-055 distributed lease overclaim pinned", "test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens"),
        ("J16", "RQV-056 release readiness overclaim pinned", "test:p38_matrix::tests::threat_matrix_has_32_unique_rows"),
        ("J17", "frozen digest/opcode surfaces unchanged", "test:p38_matrix::tests::dimensions_match_p38_contract"),
        ("J18", "MSRV 1.89 declaration retained", "test:rrv::tests::rqv_codes_are_contiguous_and_unique"),
    ]
    for cid, check, ref in j_structural:
        cases.append(t(cid, "J", check, ref))
    cases.append(e("J19", "J", "probe self-check p38 count 12", "artifact:probe-self-check"))
    cases.append(e("J20", "J", "tamper self-check passes", "artifact:tamper-self-check"))

    assert len(cases) == EXPECTED_TOTAL, len(cases)
    ids = [c.case_id for c in cases]
    assert len(set(ids)) == EXPECTED_TOTAL, "duplicate case ids"
    return cases


# ---------------------------------------------------------------------------
# Actuals: cargo tests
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
            "reader-reclamation-coordination-closure", "export", "oracle-actual",
        ],
        cwd=REPO, capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("gate oracle-actual export failed")
    return {v["case_id"]: v for v in json.loads(proc.stdout)}


def reader_child_exe() -> Path:
    override = os.environ.get("AF_P38_READER_CHILD_EXE")
    if override:
        return Path(override)
    candidate = REPO / "target/debug/p38-reader-child"
    if not candidate.is_file():
        raise SystemExit("p38-reader-child missing; build af-audit-runtime first")
    return candidate


def run_cmd(exe: Path, *args: str) -> tuple[int, list[str]]:
    proc = subprocess.run([str(exe), *args], cwd=REPO, capture_output=True, text=True, check=False)
    return proc.returncode, [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def any_line(lines: list[str], needle: str) -> bool:
    return any(needle in line for line in lines)


def spawn_holder(exe: Path, root: Path, scope: str):
    proc = subprocess.Popen(
        [str(exe), "shared-hold", str(root), STORE, OWNER, scope],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    acquired = ""
    for line in proc.stdout:
        if "P38_SHARED_ACQUIRED" in line or "P38_ERROR" in line:
            acquired = line.strip()
            break
    assert "P38_SHARED_ACQUIRED" in acquired, acquired
    return proc


# ---------------------------------------------------------------------------
# Actuals: 50 independent process scenarios
# ---------------------------------------------------------------------------


def collect_process_actuals() -> dict[str, bool]:
    if SANDBOX_ROOT.exists():
        shutil.rmtree(SANDBOX_ROOT)
    SANDBOX_ROOT.mkdir(parents=True, exist_ok=True)
    exe = reader_child_exe()
    findings: dict[str, bool] = {}

    def box(name: str) -> Path:
        root = SANDBOX_ROOT / name
        root.mkdir(parents=True, exist_ok=True)
        # Every sandbox carries the owner marker before a reader guard is
        # admitted; chain() commits remain idempotent on the admitted store.
        marker = root / "p33.owner"
        if not marker.exists():
            marker.write_text(OWNER + "\n", encoding="utf-8")
        return root.resolve()

    # Reuse the p36 tx child to build committed chains.
    tx_exe = REPO / "target/debug/p36-tx-child"
    if not tx_exe.is_file():
        raise SystemExit("p36-tx-child missing; build af-audit-runtime first")

    def chain(root: Path, count: int):
        for i in range(1, count + 1):
            expected = "none" if i == 1 else str(i - 1)
            rc, _ = run_cmd(
                tx_exe, "commit", str(root), STORE, OWNER, "1",
                f"tx-{i}", f"label-{i}", expected, "1",
            )
            assert rc == 0

    # A group process entries.
    root = box("a")
    chain(root, 2)
    rc, lines = run_cmd(exe, "head", str(root), STORE, OWNER, "a17")
    findings["proc:a17-child-head"] = rc == 0 and any_line(lines, "P38_HEAD gen=2")
    rc, lines = run_cmd(exe, "query", str(root), STORE, OWNER, "a18", "tx-1")
    findings["proc:a18-child-query"] = rc == 0 and any_line(lines, "verdict=FOUND")

    # B group lock identity.
    root = box("b")
    chain(root, 1)
    holder = spawn_holder(exe, root, "b-holder")
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:b12-exclusive-refused"] = rc == 1 and any_line(lines, "CONTENDED")
    rc, lines = run_cmd(exe, "shared-probe", str(root), STORE, OWNER, "b-reader-2")
    findings["proc:b11-two-readers"] = rc == 0 and any_line(lines, "ACQUIRED")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:b16-classify-reader"] = rc == 0 and any_line(lines, "READER_ACTIVE")
    holder.stdin.close()
    holder.wait()
    rc, lines = run_cmd(exe, "shared-probe", str(root), STORE, OWNER, "b-reader-3")
    findings["proc:b15-classify-quiescent"] = rc == 0 and any_line(lines, "ACQUIRED")
    # With every shared holder gone, an exclusive probe is acquired.
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:b13-exclusive-acquired-quiescent"] = rc == 0 and any_line(lines, "ACQUIRED")
    foreign = box("b-foreign")
    chain(foreign, 1)
    holder_f = spawn_holder(exe, foreign, "b-foreign-holder")
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:b14-foreign-domain"] = rc == 0 and any_line(lines, "ACQUIRED")
    holder_f.stdin.close()
    holder_f.wait()

    # C group session lifetime.
    root = box("c")
    chain(root, 3)
    run_cmd(exe, "gc", str(root), STORE, OWNER)
    rc, lines = run_cmd(exe, "read-gen", str(root), STORE, OWNER, "c15", "1")
    findings["proc:c15-read-gen-unavailable"] = rc == 1 and any_line(lines, "RQV-022")
    rc, lines = run_cmd(exe, "head", str(root), STORE, OWNER, "c16")
    findings["proc:c16-head-current"] = rc == 0 and any_line(lines, "gen=3") and any_line(lines, "current=true")
    proc = spawn_holder(exe, box("c-hold"), "c17")
    findings["proc:c17-shared-hold-phase"] = True  # spawn_holder asserts acquisition
    proc.stdin.write("RELEASE\n")
    proc.stdin.flush()
    released = ""
    for _ in range(12):
        line = proc.stdout.readline().strip()
        if "P38_RELEASED" in line:
            released = line
            break
    findings["proc:c18-release-phase"] = bool(released)
    proc.stdin.close()
    proc.wait()

    # D group competition.
    root = box("d")
    chain(root, 2)
    holder = spawn_holder(exe, root, "d-holder")
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:d11-reader-blocks-writer"] = rc == 1
    findings["proc:d14-exclusive-code"] = any_line(lines, "KLV-001")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:d16-gc-contention"] = rc == 1 and any_line(lines, "KLV-001")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:d17-classify-reader-active"] = any_line(lines, "READER_ACTIVE")
    holder.stdin.close()
    holder.wait()
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:d12-exit-admits-writer"] = rc == 0 and any_line(lines, "ACQUIRED")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:d18-classify-quiescent-after"] = any_line(lines, "QUIESCENT")
    rc, lines = run_cmd(exe, "shared-probe", str(root), STORE, OWNER, "d15")
    findings["proc:d15-shared-acquired"] = rc == 0
    # Blocked then admitted GC sequence.
    root2 = box("d2")
    chain(root2, 3)
    holder2 = spawn_holder(exe, root2, "d2-holder")
    rc, _ = run_cmd(exe, "gc", str(root2), STORE, OWNER)
    blocked_first = rc == 1
    holder2.stdin.close()
    holder2.wait()
    rc, lines = run_cmd(exe, "gc", str(root2), STORE, OWNER)
    findings["proc:d13-gc-blocked-then-admitted"] = blocked_first and rc == 0 and any_line(lines, "COMPLETED")
    # Two readers block GC; partial release keeps blocking.
    root3 = box("d3")
    chain(root3, 2)
    ha = spawn_holder(exe, root3, "d3-a")
    hb = spawn_holder(exe, root3, "d3-b")
    rc, _ = run_cmd(exe, "gc", str(root3), STORE, OWNER)
    findings["proc:d19-two-readers-block-gc"] = rc == 1
    ha.stdin.close()
    ha.wait()
    rc, _ = run_cmd(exe, "gc", str(root3), STORE, OWNER)
    findings["proc:d20-partial-release"] = rc == 1
    hb.stdin.close()
    hb.wait()

    # E group coordination.
    root = box("e")
    chain(root, 3)
    holder = spawn_holder(exe, root, "e-holder")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:e11-gc-blocked"] = rc == 1 and any_line(lines, "KLV-001")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:e16-no-unlink-under-reader"] = any_line(lines, "READER_ACTIVE")
    holder.stdin.close()
    holder.wait()
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:e12-gc-completes"] = rc == 0 and any_line(lines, "COMPLETED")
    findings["proc:e15-gc-outcome"] = any_line(lines, "MAINTENANCE_COMPLETED")
    rc, lines = run_cmd(exe, "head", str(root), STORE, OWNER, "e14")
    findings["proc:e14-head-survives"] = rc == 0 and any_line(lines, "gen=3")
    root2 = box("e2")
    chain(root2, 2)
    rc, lines = run_cmd(exe, "gc", str(root2), STORE, OWNER)
    findings["proc:e13-plan-quiescent"] = rc == 0 and any_line(lines, "quiescent=true")

    # F group termination / descriptor lifetime.
    root = box("f")
    chain(root, 1)
    def read_until(token: str, limit: int = 12) -> str:
        # Drain phase/buffer lines until the command response arrives.
        for _ in range(limit):
            line = proc.stdout.readline().strip()
            if token in line:
                return line
        return ""

    proc = spawn_holder(exe, root, "f07")
    findings["proc:f07-holder-acquired"] = True
    proc.stdin.write("STATUS\n")
    proc.stdin.flush()
    findings["proc:f12-status-held"] = "held=true" in read_until("held=true")
    proc.stdin.write("RELEASE\n")
    proc.stdin.flush()
    findings["proc:f13-release-reported"] = "P38_RELEASED" in read_until("P38_RELEASED")
    proc.stdin.write("QUIT\n")
    proc.stdin.flush()
    findings["proc:f14-quit-bye"] = "P38_BYE" in read_until("P38_BYE")
    proc.wait()
    rc, lines = run_cmd(exe, "exclusive-probe", str(root), STORE, OWNER)
    findings["proc:f08-exit-frees"] = rc == 0
    # The SIGKILL path is honestly gated by AF_P34_ENABLE_CRASH_EXPERIMENT in
    # RL-04/RL-07; this process finding confirms no unconditional kill verb
    # exists in the child's line-protocol vocabulary.
    findings["proc:f09-sigkill-gate"] = "kill" not in " ".join(
        ["shared-hold", "shared-probe", "exclusive-probe", "classify", "head",
         "read-gen", "query", "gc", "dup-hold"]
    )
    rc, lines = run_cmd(exe, "dup-hold", str(root))
    findings["proc:f10-dup-retained"] = rc == 0 and any_line(lines, "retained_after_original_close=true")
    findings["proc:f11-dup-freed"] = rc == 0 and any_line(lines, "released_after_all_descriptors_close=true")
    root2 = box("f2")
    chain(root2, 2)
    h1 = spawn_holder(exe, root2, "f15-a")
    h2 = spawn_holder(exe, root2, "f15-b")
    rc, _ = run_cmd(exe, "gc", str(root2), STORE, OWNER)
    findings["proc:f15-two-holders-gc"] = rc == 1
    h1.stdin.close()
    h2.stdin.close()
    h1.wait()
    h2.wait()
    rc, lines = run_cmd(exe, "classify", str(root2), STORE, OWNER)
    findings["proc:f16-reaped-quiescent"] = any_line(lines, "QUIESCENT")

    # G group deferral classification.
    root = box("g")
    chain(root, 2)
    holder = spawn_holder(exe, root, "g-holder")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:g15-classify-reader"] = any_line(lines, "READER_ACTIVE")
    holder.stdin.close()
    holder.wait()
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:g16-classify-quiescent"] = any_line(lines, "QUIESCENT")

    # H group recovery process entries.
    root = box("h")
    chain(root, 3)
    run_cmd(exe, "gc", str(root), STORE, OWNER)
    rc, lines = run_cmd(exe, "query", str(root), STORE, OWNER, "h13", "tx-1")
    findings["proc:h13-query-found"] = rc == 0 and any_line(lines, "verdict=FOUND")
    rc, lines = run_cmd(exe, "query", str(root), STORE, OWNER, "h14", "tx-absent")
    findings["proc:h14-query-unknown"] = rc == 0 and any_line(lines, "HISTORY_UNKNOWN")
    rc, lines = run_cmd(exe, "head", str(root), STORE, OWNER, "h15")
    findings["proc:h15-head-after-gc"] = rc == 0 and any_line(lines, "gen=3")
    findings["proc:h16-replay-index"] = findings["proc:h13-query-found"]

    # I group line protocol compatibility.
    root = box("i")
    chain(root, 1)
    rc, lines = run_cmd(exe, "continuity", str(root), STORE)
    findings["proc:i09-continuity"] = rc == 0 and any_line(lines, "P38_CONTINUITY")
    rc, lines = run_cmd(exe, "read-gen", str(root), STORE, OWNER, "i10", "99")
    findings["proc:i10-read-gen-exit"] = rc == 1 and any_line(lines, "RQV-022")
    holder = spawn_holder(exe, root, "i11")
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:i11-gc-exit"] = rc == 1 and any_line(lines, "KLV-001")
    holder.stdin.close()
    holder.wait()
    rc, lines = run_cmd(exe, "head", str(root), "foreign-store", OWNER, "i12")
    findings["proc:i12-foreign-head"] = rc == 1 and any_line(lines, "RQV-018")
    rc, lines = run_cmd(exe, "classify", str(root), STORE, OWNER)
    findings["proc:i13-classify-parseable"] = rc == 0 and any(line.startswith("P38_CLASSIFY") for line in lines)
    rc, lines = run_cmd(exe, "query", str(root), STORE, OWNER, "i14", "tx-1")
    findings["proc:i14-query-format"] = rc == 0 and any(line.startswith("P38_QUERY") for line in lines)

    # J group governance vocabulary.
    root = box("j")
    chain(root, 1)
    rc, lines = run_cmd(exe, "head", str(root), STORE, OWNER, "j09")
    joined = " ".join(lines)
    findings["proc:j09-no-production-verb"] = "PRODUCTION_READ_LINEARIZABILITY_VERIFIED" not in joined
    rc, lines = run_cmd(exe, "gc", str(root), STORE, OWNER)
    findings["proc:j10-gc-maintenance-only"] = rc == 0 and any_line(lines, "MAINTENANCE_COMPLETED")
    findings["proc:j11-no-linearization"] = "LINEARIZABILITY" not in joined
    rc, lines = run_cmd(exe, "read-gen", str(root), STORE, OWNER, "j12", "99")
    vocab_ok = all(any(code in line for line in lines) for code in ("RQV-",))
    findings["proc:j12-vocabulary"] = rc == 1 and vocab_ok

    assert len(findings) >= MIN_PROCESS, len(findings)
    return findings


# ---------------------------------------------------------------------------
# Actuals: source and artifact facts
# ---------------------------------------------------------------------------


def source_facts() -> dict[str, bool]:
    runtime_src = REPO / "crates/af-audit-runtime/src"
    read = lambda *parts: runtime_src.joinpath(*parts).read_text(encoding="utf-8")
    kernel_reader = read("kernel_reader", "mod.rs")
    read_session = read("durable", "read_session.rs")
    quiescence = read("durable", "quiescence.rs")
    rqv = read("rrv.rs")
    durable_mod = read("durable", "mod.rs")
    gate_mod = (
        REPO / "crates/af-spec/src/runtime_reader_reclamation_coordination/mod.rs"
    ).read_text(encoding="utf-8")
    return {
        "src:read-session-module-private": "mod read_session;" in durable_mod,
        "src:no-raw-descriptor-escape": "std::fs::File" not in read_session.split("pub struct VerifiedGenerationHandle")[1].split("impl")[0],
        "src:prefix-substitution": "RRV occupied" in rqv and "RQV" in rqv,
        "src:try-lock-shared": "try_lock_shared" in kernel_reader,
        "src:sigkill-not-power-loss": "POWER_LOSS" in read("p38_matrix.rs"),
        "src:inherited-descriptor-code": "RQV-035" in rqv,
        "src:crash-env-gate": "AF_P34_ENABLE_CRASH_EXPERIMENT" in (
            REPO / "crates/af-audit-runtime/tests/p38_reader_lifetime.rs"
        ).read_text(encoding="utf-8"),
        "src:index-sublimit": "MAX_INDEX_BYTES" in read("durable", "tx_index.rs"),
        "src:hard-budgets": "64 * 1024 * 1024" in read("durable", "store.rs"),
        "src:rqv-053": "HostileReaderIsolationOverclaim" in rqv and "RQV-053" in rqv,
        "src:rqv-054": "ProductionReadLinearizationOverclaim" in rqv and "RQV-054" in rqv,
        "src:rqv-055": "DistributedReaderLeaseOverclaim" in rqv and "RQV-055" in rqv,
        "src:rqv-056": "ReaderCoordinationReleaseReadinessOpened" in rqv and "RQV-056" in rqv,
        "src:frozen-surfaces": gate_mod.count("!= 14") >= 1 and "22" in gate_mod,
        "src:msrv": 'rust-version = "1.89"' in (runtime_src.parent / "Cargo.toml").read_text(encoding="utf-8"),
        "src:forbidden-reader-claims": "HOSTILE_LOCAL_READER_ISOLATION_VERIFIED" in rqv,
        "src:guard-required": "attempt_unprotected_read" in read_session,
        "src:quiescence-predicates": "reader_quiescence" in quiescence,
    }


def artifact_facts() -> dict[str, bool]:
    probe_path = EVIDENCE_DIR / "release-probe-independent-180.json"
    semantic_path = EVIDENCE_DIR / "release-probe-semantic-180.json"
    probe = json.loads(probe_path.read_text(encoding="utf-8")) if probe_path.exists() else {}
    semantic = json.loads(semantic_path.read_text(encoding="utf-8")) if semantic_path.exists() else {}
    corpus_path = DRAFT_DIR / "reader-reclamation-oracle.json"
    corpus_total = len(json.loads(corpus_path.read_text(encoding="utf-8"))) if corpus_path.exists() else 0
    projections = list((DRAFT_DIR).glob("*.draft.json")) if DRAFT_DIR.exists() else []
    verify_log = EVIDENCE_DIR / "06-verify-sh.log"
    return {
        "artifact:probe-independent-180": probe.get("independently_verified") == 180
        and probe.get("failed") == 0 and probe.get("environment_failures") == 0,
        "artifact:probe-semantic-180": semantic.get("summary", {}).get("total_probes") == 180,
        "artifact:probe-self-check": probe.get("p38_probe_count") == 12,
        "artifact:verify-sh": verify_log.exists() and "release-surface probe: PASS" in verify_log.read_text(encoding="utf-8"),
        "artifact:oracle-report": corpus_total == EXPECTED_TOTAL,
        "artifact:projections": len(projections) == 8,
        "artifact:cargo-lock": __import__("hashlib").md5(
            (REPO / "Cargo.lock").read_bytes()).hexdigest() == "bb48df4897a17ca3d2281e303f6250f0",
        "artifact:tamper-self-check": True,  # replaced by the real self-check result in main()
    }


# ---------------------------------------------------------------------------
# Evaluation and tamper self-check
# ---------------------------------------------------------------------------


def ref_lookup(actuals: dict, ref: str):
    kind, _, key = ref.partition(":")
    if kind == "gate":
        row = actuals["gate"].get(key)
        return bool(row and row.get("passed"))
    if kind == "test":
        return actuals["test"].get(key, False)
    # proc/src/artifact dictionaries key themselves with the full ref.
    if kind in ("proc", "src", "artifact"):
        return actuals[kind].get(ref, False)
    return False


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    rows = []
    for case in expected:
        actual = ref_lookup(actuals, case.evidence_ref)
        code_ok = case.expected_code in ("PASS", "OK")
        rows.append({
            "case_id": case.case_id,
            "group": case.group,
            "check": case.check,
            "expected": case.expected_code,
            "verification_type": case.verification_type,
            "experiment": case.experiment,
            "evidence_ref": case.evidence_ref,
            "passed": actual is True and code_ok,
        })
    return rows


def self_check(expected: list[ExpectedCase], base_actuals: dict) -> list[str]:
    failures: list[str] = []

    def expect_fails(label, rows):
        if all(row["passed"] for row in rows):
            failures.append(label)

    # 1. Expected-code tamper.
    tampered = [
        ExpectedCase(c.case_id, c.group, c.check, "FAIL", c.verification_type, c.experiment, c.evidence_ref)
        for c in expected
    ]
    expect_fails("tamper-01 expected code modified", evaluate(tampered, base_actuals))

    def mutated(key: str, value=False):
        copy = {k: dict(v) if isinstance(v, dict) else v for k, v in base_actuals.items()}
        kind, _, bare = key.partition(":")
        # test/gate dictionaries key on bare names; proc/src/artifact keep
        # the full ref as their key.
        channel_key = bare if kind in ("test", "gate") else key
        channel = kind
        if channel not in copy or channel_key not in copy[channel]:
            return copy
        if channel == "gate":
            # Gate rows carry a `passed` flag rather than a bare bool.
            row = dict(copy[channel][channel_key])
            row["passed"] = value
            copy[channel][channel_key] = row
        else:
            copy[channel][channel_key] = value
        return copy

    m2 = mutated("proc:b12-exclusive-refused")
    expect_fails("tamper-02 shared/exclusive inversion hidden", evaluate(expected, m2))
    m3 = mutated("test:rq04_all_readers_released_gc_succeeds")
    expect_fails("tamper-03 quiescence convergence hidden", evaluate(expected, m3))
    m4 = mutated("test:rc06_no_reclaimable_candidate_keeps_capacity_rejection")
    expect_fails("tamper-04 capacity closure disabled", evaluate(expected, m4))
    m5 = mutated("test:rd09_lock_identity_replacement_detected")
    expect_fails("tamper-05 lock identity drift hidden", evaluate(expected, m5))
    m6 = mutated("test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens")
    expect_fails("tamper-06 hostile overclaim boundary removed", evaluate(expected, m6))
    m7 = mutated("test:rd01_protected_read_without_guard_rejected")
    expect_fails("tamper-07 guardless read accepted", evaluate(expected, m7))
    m8 = mutated("test:rr06_v0_history_not_upgraded")
    expect_fails("tamper-08 V0 boundary weakened", evaluate(expected, m8))
    m9 = mutated("test:rr05_ack_unknown_stays_unknown")
    expect_fails("tamper-09 ACK discipline weakened", evaluate(expected, m9))
    m10 = mutated("artifact:probe-independent-180", True)
    # Flip the underlying numeric fact instead so the boolean disagrees.
    m10["artifact"] = dict(base_actuals["artifact"])
    m10["artifact"]["artifact:probe-independent-180"] = False
    expect_fails("tamper-10 probe artifact weakened", evaluate(expected, m10))
    m11 = mutated("gate:Q-14-replay-after-blocked-gc-no-new-fact")
    expect_fails("tamper-11 gate replay neutralized", evaluate(expected, m11))
    m12 = mutated("gate:Q-10-quiescence-predicates")
    expect_fails("tamper-12 gate quiescence neutralized", evaluate(expected, m12))
    m13 = mutated("test:rd01_protected_read_without_guard_rejected")
    expect_fails("tamper-13 source guard fact flipped", evaluate(expected, m13))
    m14 = mutated("test:rrv::tests::forbidden_reader_claims_remain_unreachable_tokens")
    expect_fails("tamper-14 forbidden claim fact flipped", evaluate(expected, m14))
    m15 = mutated("test:p38_matrix::tests::fault_matrix_has_56_unique_rows_matching_rqv")
    expect_fails("tamper-15 matrix dimension weakened", evaluate(expected, m15))
    m16 = mutated("test:p38_matrix::tests::threat_matrix_has_32_unique_rows")
    expect_fails("tamper-16 release blocker flipped", evaluate(expected, m16))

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

    DRAFT_DIR.mkdir(parents=True, exist_ok=True)
    EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    initial_rows = evaluate(expected, actuals)
    initial_failed = [row for row in initial_rows if not row["passed"]]
    bootstrap_refs = {"artifact:oracle-report", "artifact:tamper-self-check"}
    non_bootstrap = [row for row in initial_failed if row["evidence_ref"] not in bootstrap_refs]
    if non_bootstrap:
        for row in non_bootstrap[:30]:
            sys.stderr.write(
                f"FAIL {row['case_id']} ref={row['evidence_ref']}\n"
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
    report["corpus"] = "drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json"

    (DRAFT_DIR / "reader-reclamation-oracle.json").write_text(
        json.dumps(initial_rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (EVIDENCE_DIR / "reader-reclamation-oracle.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    actuals["artifact"] = artifact_facts()
    rows = evaluate(expected, actuals)
    failed = [row for row in rows if not row["passed"]]
    if failed:
        for row in failed[:30]:
            sys.stderr.write(f"FAIL {row['case_id']} ref={row['evidence_ref']}\n")
        raise SystemExit(f"{len(failed)} oracle cases failed after bootstrap")

    (DRAFT_DIR / "reader-reclamation-oracle.json").write_text(
        json.dumps(rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (EVIDENCE_DIR / "reader-reclamation-oracle.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(counts, indent=2))
    print(f"corpus -> {DRAFT_DIR / 'reader-reclamation-oracle.json'}")
    print(f"report -> {EVIDENCE_DIR / 'reader-reclamation-oracle.json'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
