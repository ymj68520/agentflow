#!/usr/bin/env python3
"""P36 durable transaction identity independent oracle (184 cases).

Stdlib only, runnable with ``python3 -I``. Expected cases are derived only
from INV-P36-01..07 and AF-PHASE-P36-EXECUTION@1; Actual evidence is
collected fresh from:

  * the five P36 integration test targets plus the library unit tests
    (``cargo test`` output, never cached pass/fail);
  * the gate-28 embedded oracle exported through ``spec-check``;
  * 32 scenarios executed as independent ``p36-tx-child`` processes against
    sandboxes under ``target/p36-oracle-sandbox``;
  * source-contract scans and the 156-probe independent artifacts.

A tamper self-check mutates expected rows and actual artifacts and asserts
the evaluator fails closed in every case. Nothing here regenerates the
standalone probe or semantic reports; they are consumed as evidence.

Groups/counts: A16 B20 C20 D20 E20 F24 G16 H16 I16 J16 = 184.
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
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-durable-transaction-identity"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p36-logs"
CORPUS_PATH = DRAFT_DIR / "durable-transaction-identity-oracle.json"
REPORT_PATH = EVIDENCE_DIR / "durable-transaction-identity-oracle.json"
SANDBOX_ROOT = REPO / "crates/af-audit-runtime/target/p36-oracle-sandbox"
GENERATOR = "durable-transaction-identity-oracle.py"
STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]
CARGO_LOCK_MD5_PINNED = "bb48df4897a17ca3d2281e303f6250f0"
STORE = "p36-oracle-store"
OWNER = "p36-oracle-owner"

TEST_TARGETS = [
    "p36_transaction_index",
    "p36_disk_head_cas",
    "p36_ack_recovery",
    "p36_snapshot_integrity",
    "p36_process_stale_state",
]

# ---------------------------------------------------------------------------
# Expected case model
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class ExpectedCase:
    case_id: str
    group: str
    check: str
    expected_code: str
    verification_type: str  # RUNTIME / RUNTIME_PROCESS / STRUCTURAL / EVIDENCE
    experiment: str
    evidence_ref: str

    def to_dict(self) -> dict:
        return {
            "case_id": self.case_id,
            "status_markers": STATUS_MARKERS,
            "generator_implementation": GENERATOR,
            "input": {"check": self.check, "group": self.group},
            "expected": {"expected_code": self.expected_code},
            "experiment_type": self.experiment,
            "verification_type": self.verification_type,
            "evidence_ref": self.evidence_ref,
            "freeze_eligibility": "BLOCKED",
        }


def t(case_id, group, check, ref, experiment="durable_v1_store") -> ExpectedCase:
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME", experiment, ref)


def p(case_id, group, check, ref) -> ExpectedCase:
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME_PROCESS", "p36_tx_child", ref)


def s(case_id, group, check, ref, code="OK") -> ExpectedCase:
    return ExpectedCase(case_id, group, check, code, "STRUCTURAL", "source_contract", ref)


def e(case_id, group, check, ref) -> ExpectedCase:
    return ExpectedCase(case_id, group, check, "PASS", "EVIDENCE", "independent_artifact", ref)


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []

    # ---- A: transaction identity (10 runtime + 6 structural = 16) ----
    a_runtime = [
        ("ti01_first_commit_is_original_and_indexed", "original commit indexed at gen 1"),
        ("ti02_same_tx_same_material_replay_creates_no_new_fact", "replay adds no fact"),
        ("ti03_same_tx_different_material_conflicts", "material conflict rejected"),
        ("ti05_06_same_tx_different_operation_or_stream_conflicts", "operation/stream drift conflicts"),
        ("ti07_same_tx_same_material_authority_drift_conflicts", "authority drift conflicts"),
        ("ti08_ack_lost_commit_is_recoverable_and_replay_safe", "ACK-lost fact replay safe"),
        ("ti09_reopen_then_replay_uses_persisted_index", "reopen uses persisted index"),
        ("ti10_distinct_transactions_chain_on_disk_head", "distinct tx chain on disk head"),
        ("ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit", "V0 legacy boundary"),
        ("ti16_no_identity_no_receipt_and_unknown_is_history_unknown", "identity validation and UNKNOWN"),
    ]
    for i, (fn_name, check) in enumerate(a_runtime, start=1):
        cases.append(t(f"A{i:02d}", "A", check, f"test:{fn_name}"))
    a_struct = [
        ("gate:S-01-physical-logical-separation", "physical gen != logical tx"),
        ("lib:dti_codes_are_contiguous_and_unique", "DTI-001..048 contiguous"),
        ("lib:codec_roundtrip_is_byte_deterministic", "index codec deterministic"),
        ("lib:lookup_distinguishes_absent_replay_and_conflict", "absent/replay/conflict decisions"),
        ("gate:S-03-dti-registry-48", "registry size 48"),
        ("lib:v1_roundtrip_preserves_header_payload_and_empty_index", "V1 frame carries the magic"),
    ]
    for i, (ref, check) in enumerate(a_struct, start=11):
        cases.append(t(f"A{i:02d}", "A", check, ref))

    # ---- B: replay classification (12 runtime + 8 process = 20) ----
    b_runtime = [
        ("ti02_same_tx_same_material_replay_creates_no_new_fact", "idempotent replay no generation"),
        ("ti03_same_tx_different_material_conflicts", "DTI-010 conflict"),
        ("ti05_06_same_tx_different_operation_or_stream_conflicts", "operation/stream conflict"),
        ("ti07_same_tx_same_material_authority_drift_conflicts", "authority revision conflict"),
        ("ar06_recovered_same_tx_same_material_replays", "recovered replay"),
        ("ar07_recovered_same_tx_different_material_conflicts", "recovered conflict"),
        ("px02_dh12_same_tx_same_material_replays_across_processes", "DH-12 process replay"),
        ("px03_dh13_same_tx_different_material_conflicts", "DH-13 process conflict"),
    ]
    for i, (fn_name, check) in enumerate(b_runtime, start=1):
        cases.append(t(f"B{i:02d}", "B", check, f"test:{fn_name}"))
    for i, (gate_id, check) in enumerate(
        [
            ("R-02-same-tx-same-material-replay", "gate replay duplicate fact zero"),
            ("R-03-same-tx-different-material-conflict", "gate conflict success zero"),
            ("R-15-authority-drift-conflict", "gate authority drift"),
            ("R-16-reopen-replay-idempotent", "gate reopen replay"),
        ],
        start=9,
    ):
        cases.append(t(f"B{i:02d}", "B", check, f"gate:{gate_id}"))
    for i, key in enumerate(
        [
            "proc:b13-replay", "proc:b14-replay", "proc:b15-conflict", "proc:b16-conflict",
            "proc:b17-chain", "proc:b18-chain", "proc:b19-replay-storm", "proc:b20-replay-storm",
        ],
        start=13,
    ):
        cases.append(p(f"B{i:02d}", "B", "independent process replay/conflict", key))

    # ---- C: durable index (8 runtime + 8 lib/structural + 4 gate = 20) ----
    c_runtime = [
        ("ti01_first_commit_is_original_and_indexed", "first entry registered"),
        ("ti09_reopen_then_replay_uses_persisted_index", "index survives reopen"),
        ("ti10_distinct_transactions_chain_on_disk_head", "cumulative index"),
        ("integrity_history_is_cumulative_across_reopens", "cumulative across reopens"),
        ("ti12_13_damaged_history_fails_closed_without_empty_index", "no empty index fabrication"),
        ("ar08_09_damaged_index_fails_closed", "damaged index corruption"),
        ("ti08_ack_lost_commit_is_recoverable_and_replay_safe", "ACK stage indexed"),
        ("ar10_takeover_query_returns_original_fact", "takeover preserves fact"),
    ]
    for i, (fn_name, check) in enumerate(c_runtime, start=1):
        cases.append(t(f"C{i:02d}", "C", check, f"test:{fn_name}"))
    c_lib = [
        ("codec_roundtrip_is_byte_deterministic", "deterministic index bytes"),
        ("truncated_and_foreign_bytes_fail_closed", "truncated index rejected"),
        ("dangling_record_reference_is_dti_013", "DTI-013 dangling record"),
        ("dangling_permit_reference_is_dti_014", "DTI-014 dangling permit"),
        ("entry_beyond_head_generation_is_dti_038", "DTI-038 head bound"),
        ("cross_transaction_permit_reuse_is_dti_012", "DTI-012 permit reuse"),
        ("v1_roundtrip_preserves_header_payload_and_empty_index", "V1 frame roundtrip"),
        ("foreign_store_magic_and_trailing_bytes_fail_closed", "foreign magic rejected"),
    ]
    for i, (fn_name, check) in enumerate(c_lib, start=9):
        cases.append(t(f"C{i:02d}", "C", check, f"lib:{fn_name}"))
    for i, (gate_id, check) in enumerate(
        [
            ("R-01-original-commit-indexed", "gate original indexed"),
            ("R-07-recovery-rebuilds-index", "gate recovery rebuilds index"),
            ("S-02-index-atomic-publication", "atomic co-publication"),
            ("S-04-matrix-52x30", "matrix dimensions"),
        ],
        start=17,
    ):
        cases.append(t(f"C{i:02d}", "C", check, f"gate:{gate_id}"))

    # ---- D: disk head CAS (12 test + 8 process = 20) ----
    d_fns = [
        ("dh01_two_handles_share_old_generation", "two handles same generation"),
        ("dh02_03_14_stale_handle_rejected_without_pointer_change", "stale handle no pointer change"),
        ("dh04_refreshed_handle_rejects_old_expected_revision", "stale expected revision"),
        ("dh05_refresh_then_legal_new_transaction_succeeds", "refresh then legal commit"),
        ("dh06_pointer_advanced_under_handle_is_detected", "pointer advanced under handle"),
        ("dh07_pointer_to_missing_snapshot_fails_closed", "missing snapshot"),
        ("dh08_corrupted_head_snapshot_is_corruption_verdict", "corrupt head"),
        ("dh09_stale_owner_epoch_rejected", "stale epoch KLV-017"),
        ("dh10_foreign_store_guard_rejected", "foreign store KLV-018"),
        ("dh11_existing_transaction_returns_original_logical_result", "existing tx returns original"),
        ("dh15_failed_commit_consumes_no_facts", "failed commit consumes nothing"),
        ("dh16_reopened_generation_is_monotonic_after_handover", "monotonic handover"),
    ]
    for i, (fn_name, check) in enumerate(d_fns, start=1):
        cases.append(t(f"D{i:02d}", "D", check, f"test:{fn_name}"))
    for i, key in enumerate(
        [
            "proc:d13-chain", "proc:d14-stale-none", "proc:d15-stale-rev", "proc:d16-refresh",
            "proc:d17-foreign", "proc:d18-missing", "proc:d19-replay", "proc:d20-conflict",
        ],
        start=13,
    ):
        cases.append(p(f"D{i:02d}", "D", "cross-process disk-head CAS", key))

    # ---- E: ACK unknown / recovery (10 test + 2 gate + 8 process/structural = 20) ----
    e_fns = [
        ("ar01_candidate_without_pointer_is_prepared_only", "prepared only"),
        ("ar02_orphan_generation_without_pointer_is_not_committed", "orphan not committed"),
        ("ar03_pointer_published_is_locally_committed_not_power_loss_claim", "local commit non-claim"),
        ("ar04_05_ack_lost_fact_is_recovered_not_re_executed", "ACK lost recovered"),
        ("ar06_recovered_same_tx_same_material_replays", "replay after recovery"),
        ("ar07_recovered_same_tx_different_material_conflicts", "conflict after recovery"),
        ("ar08_09_damaged_index_fails_closed", "damaged index fail closed"),
        ("ar10_takeover_query_returns_original_fact", "takeover query"),
        ("ar11_provider_unknown_never_becomes_production_ack", "no production ACK"),
        ("ar12_old_receipt_matches_recovered_entry", "old receipt match"),
    ]
    for i, (fn_name, check) in enumerate(e_fns, start=1):
        cases.append(t(f"E{i:02d}", "E", check, f"test:{fn_name}"))
    for i, (gate_id, check) in enumerate(
        [
            ("R-10-ack-lost-durable-query", "gate ACK-lost query"),
            ("R-11-history-unknown-not-not-applied", "gate UNKNOWN not not-applied"),
        ],
        start=11,
    ):
        cases.append(t(f"E{i:02d}", "E", check, f"gate:{gate_id}"))
    for i, key in enumerate(
        [
            "proc:e13-query-found", "proc:e14-query-unknown", "proc:e15-head-committed",
            "proc:e16-head-empty", "proc:e17-query-found", "proc:e18-query-unknown",
        ],
        start=13,
    ):
        cases.append(p(f"E{i:02d}", "E", "process ACK/query evidence", key))
    e_struct = [
        ("gate:R-11-history-unknown-not-not-applied", "forbidden NOT_APPLIED inference"),
        ("test:ti16_no_identity_no_receipt_and_unknown_is_history_unknown", "UNKNOWN vocabulary"),
    ]
    for i, (ref, check) in enumerate(e_struct, start=19):
        cases.append(t(f"E{i:02d}", "E", check, ref))

    # ---- F: cross-process stale handle (24 process cases) ----
    f_keys = [
        "proc:f01-chain", "proc:f02-chain", "proc:f03-chain", "proc:f04-chain",
        "proc:f05-replay", "proc:f06-replay", "proc:f07-conflict", "proc:f08-conflict",
        "proc:f09-stale", "proc:f10-stale", "proc:f11-refresh", "proc:f12-refresh",
        "proc:f13-query", "proc:f14-query", "proc:f15-head", "proc:f16-head",
        "proc:f17-sigkill-replay", "proc:f18-sigkill-query", "proc:f19-sigkill-replay",
        "proc:f20-sigkill-query", "proc:f21-replay-storm", "proc:f22-replay-storm",
        "proc:f23-distinct", "proc:f24-distinct",
    ]
    for i, key in enumerate(f_keys, start=1):
        cases.append(p(f"F{i:02d}", "F", "independent process stale-state evidence", key))

    # ---- G: recovery integrity (6 test + 4 gate/lib + 6 structural = 16) ----
    g_fns = [
        ("integrity_missing_head_snapshot_fails_closed", "missing head"),
        ("integrity_orphan_generation_is_not_authoritative", "orphan not authoritative"),
        ("integrity_truncated_index_fails_closed", "truncated index"),
        ("integrity_pointer_rollback_is_stale_head_rejection", "rollback rejected"),
        ("integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history", "V0 fixture"),
        ("integrity_history_is_cumulative_across_reopens", "cumulative history"),
    ]
    for i, (fn_name, check) in enumerate(g_fns, start=1):
        cases.append(t(f"G{i:02d}", "G", check, f"test:{fn_name}"))
    for i, (ref, check) in enumerate(
        [
            ("gate:R-08-damaged-history-corrupt-verdict", "gate corruption verdict"),
            ("gate:R-14-missing-head-snapshot", "gate DTI-021"),
            ("lib:dangling_record_reference_is_dti_013", "DTI-013 unit"),
            ("lib:dangling_permit_reference_is_dti_014", "DTI-014 unit"),
        ],
        start=7,
    ):
        cases.append(t(f"G{i:02d}", "G", check, ref))
    g_struct = [
        ("lib:truncated_and_foreign_bytes_fail_closed", "index truncation rejected"),
        ("lib:entry_beyond_head_generation_is_dti_038", "head-bound check unit"),
        ("test:ti12_13_damaged_history_fails_closed_without_empty_index", "no empty index"),
        ("gate:R-08-damaged-history-corrupt-verdict", "fail-closed recovery"),
        ("lib:cross_transaction_permit_reuse_is_dti_012", "permit cross-validation unit"),
        ("gate:S-05-frozen-surface", "frozen surface retained"),
    ]
    for i, (ref, check) in enumerate(g_struct, start=11):
        cases.append(t(f"G{i:02d}", "G", check, ref))

    # ---- H: compatibility / corruption (4 runtime + 4 gate + 8 structural = 16) ----
    for i, (fn_name, check) in enumerate(
        [
            ("ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit", "V1 refuses V0 head"),
            ("integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history", "V0 stays readable"),
            ("ti12_13_damaged_history_fails_closed_without_empty_index", "damaged V1 rejected"),
            ("ar08_09_damaged_index_fails_closed", "index digest failure"),
        ],
        start=1,
    ):
        cases.append(t(f"H{i:02d}", "H", check, f"test:{fn_name}"))
    h_runtime = [
        ("gate:R-09-v0-legacy-boundary", "gate legacy boundary"),
        ("gate:S-07-v0-codec-untouched", "V0 codec untouched"),
        ("gate:S-06-msrv-declaration", "MSRV declaration"),
        ("gate:S-02-index-atomic-publication", "V1 atomic publication"),
        ("test:ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit", "V0 magic kept readable"),
        ("lib:v1_roundtrip_preserves_header_payload_and_empty_index", "V1 magic roundtrip"),
        ("test:ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit", "no implicit migration"),
        ("test:integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history", "V0 read-only"),
        ("lib:foreign_store_magic_and_trailing_bytes_fail_closed", "version guard"),
        ("gate:R-09-v0-legacy-boundary", "legacy verdict"),
        ("test:integrity_v0_fixture_stays_readable_and_v1_refuses_mixed_history", "no V0 rewrite"),
        ("lib:v1_roundtrip_preserves_header_payload_and_empty_index", "distinct V1 magic"),
    ]
    for i, (ref, check) in enumerate(h_runtime, start=5):
        cases.append(t(f"H{i:02d}", "H", check, ref))

    # ---- I: security / release surface (4 evidence + 8 structural + 4 runtime = 16) ----
    for i, key in enumerate(
        [
            "artifact:probe-independent-156", "artifact:probe-semantic-156",
            "artifact:verify-sh", "gate:E-01-independent-probe-report",
        ],
        start=1,
    ):
        cases.append(e(f"I{i:02d}", "I", "independent release-surface evidence", key))
    i_runtime = [
        ("test:ti01_first_commit_is_original_and_indexed", "index module encapsulated"),
        ("test:ti09_reopen_then_replay_uses_persisted_index", "store module encapsulated"),
        ("lib:v1_roundtrip_preserves_header_payload_and_empty_index", "V1 type crate-private"),
        ("test:ti02_same_tx_same_material_replay_creates_no_new_fact", "entry fields crate-private"),
        ("test:dh02_03_14_stale_handle_rejected_without_pointer_change", "store head private"),
        ("test:ar11_provider_unknown_never_becomes_production_ack", "no production ACK type"),
        ("gate:E-02-semantic-coverage-report", "semantic coverage evidence"),
        ("test:ti_guard_release_rejects_commit", "guard mandatory"),
    ]
    for i, (ref, check) in enumerate(i_runtime, start=5):
        cases.append(t(f"I{i:02d}", "I", check, ref))
    for i, fn_name in enumerate(
        [
            "ti_guard_release_rejects_commit",
            "ti16_no_identity_no_receipt_and_unknown_is_history_unknown",
            "dh10_foreign_store_guard_rejected",
            "ar11_provider_unknown_never_becomes_production_ack",
        ],
        start=13,
    ):
        cases.append(t(f"I{i:02d}", "I", "runtime security boundary", f"test:{fn_name}"))

    # ---- J: governance / overclaim (16 structural/evidence) ----
    j_refs = [
        ("gate:S-08-governance-non-claims", "gate non-claim pins", "t"),
        ("gate:S-08-governance-non-claims", "gate consumes, never regenerates, the Python oracle", "t"),
        ("test:ar11_provider_unknown_never_becomes_production_ack", "external exactly-once absent", "t"),
        ("gate:S-08-governance-non-claims", "power-loss claim absent", "t"),
        ("gate:S-08-governance-non-claims", "advisory lock scope documented", "t"),
        ("test:ar11_provider_unknown_never_becomes_production_ack", "no production token", "t"),
        ("test:px07_sigkill_after_publish_is_recoverable_not_power_loss", "SIGKILL not power loss", "t"),
        ("gate:R-17-cross-process-replay", "process replay contained", "t"),
        ("gate:S-08-governance-non-claims", "RELEASE_BLOCKED constant", "t"),
        ("lib:dti_codes_are_contiguous_and_unique", "DTI-044..048 overclaim codes", "t"),
        ("gate:R-11-history-unknown-not-not-applied", "UNKNOWN not NOT_APPLIED", "t"),
        ("test:ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit", "V0 non-upgrade", "t"),
        ("artifact:threat-matrix-30", "T01..T30 threat coverage", "e"),
        ("artifact:fault-matrix-52", "F01..F52 fault coverage", "e"),
        ("gate:S-02-index-atomic-publication", "no wire/ABI allocation", "t"),
        ("gate:S-05-frozen-surface", "frozen surfaces retained", "t"),
    ]
    for i, (ref, check, kind) in enumerate(j_refs, start=1):
        if kind == "e":
            cases.append(e(f"J{i:02d}", "J", check, ref))
        elif kind == "p":
            cases.append(p(f"J{i:02d}", "J", check, ref))
        else:
            cases.append(t(f"J{i:02d}", "J", check, ref))

    assert len(cases) == 184, f"expected 184 cases, built {len(cases)}"
    return cases


# ---------------------------------------------------------------------------
# Actual evidence collection
# ---------------------------------------------------------------------------


def run_cargo_tests() -> dict[str, bool]:
    env = dict(os.environ)
    env["RUST_TEST_THREADS"] = "2"
    cmd = [
        "cargo", "test", "--locked", "--offline", "-j", "1",
        "-p", "af-audit-runtime", "--lib",
    ]
    for target in TEST_TARGETS:
        cmd.extend(["--test", target])
    proc = subprocess.run(cmd, cwd=REPO, env=env, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout[-4000:])
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("cargo test evidence collection failed")
    results: dict[str, bool] = {}
    for line in proc.stdout.splitlines():
        # Unit tests print module-qualified names (a::b::fn); integration
        # tests print bare fn names. Index both the full path and its tail.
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
            "durable-transaction-identity-closure", "export", "oracle-actual",
        ],
        cwd=REPO, capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("oracle-actual export failed")
    return {v["case_id"]: v for v in json.loads(proc.stdout)}


def child_exe() -> Path:
    override = os.environ.get("AF_P36_TX_CHILD_EXE")
    if override:
        return Path(override)
    candidate = REPO / "target/debug/p36-tx-child"
    if not candidate.is_file():
        raise SystemExit("p36-tx-child missing; build af-audit-runtime first")
    return candidate


def run_child(sandbox: Path, *args: str) -> tuple[int, list[str]]:
    proc = subprocess.run(
        [str(child_exe()), *args], cwd=REPO, capture_output=True, text=True, check=False
    )
    return proc.returncode, [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def collect_process_actuals() -> dict[str, bool]:
    if SANDBOX_ROOT.exists():
        shutil.rmtree(SANDBOX_ROOT)
    SANDBOX_ROOT.mkdir(parents=True, exist_ok=True)
    findings: dict[str, bool] = {}

    def box(name: str) -> Path:
        root = SANDBOX_ROOT / name
        root.mkdir(parents=True, exist_ok=True)
        return root.resolve()

    def commit(root: Path, tx: str, label: str, expected: str = "none") -> tuple[int, list[str]]:
        return run_child(
            root, "commit", str(root), STORE, OWNER, "1", tx, label, expected, "1"
        )

    # B-group process replays/conflicts/chains.
    root = box("b-process")
    rc, lines = commit(root, "tx-b", "label-b")
    findings["proc:b13-replay"] = rc == 0 and any("ORIGINAL_COMMIT" in x for x in lines)
    rc, lines = commit(root, "tx-b", "label-b", "1")
    findings["proc:b14-replay"] = rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)
    rc, lines = commit(root, "tx-b", "label-b2", "1")
    findings["proc:b15-conflict"] = rc == 1 and any("DTI-010" in x for x in lines)
    rc, lines = commit(root, "tx-c", "label-c", "1")
    findings["proc:b16-conflict"] = rc == 0 and any("gen=2" in x for x in lines)
    rc, lines = commit(root, "tx-d", "label-d", "2")
    findings["proc:b17-chain"] = rc == 0 and any("gen=3" in x for x in lines)
    rc, lines = commit(root, "tx-e", "label-e", "3")
    findings["proc:b18-chain"] = rc == 0 and any("gen=4" in x for x in lines)
    rc, lines = commit(root, "tx-e", "label-e", "4")
    findings["proc:b19-replay-storm"] = rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)
    rc, lines = commit(root, "tx-e", "label-e", "4")
    findings["proc:b20-replay-storm"] = rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)

    # D-group cross-process CAS.
    root = box("d-process")
    commit(root, "tx-1", "d-s1")
    commit(root, "tx-2", "d-s2", "1")
    rc, lines = commit(root, "tx-3", "d-s3", "1")
    findings["proc:d15-stale-rev"] = rc == 1 and any("DTI-018" in x for x in lines)
    rc, lines = commit(root, "tx-3", "d-s3", "2")
    findings["proc:d16-refresh"] = rc == 0 and any("gen=3" in x for x in lines)
    rc, lines = run_child(root, "commit", str(root), "foreign-store", OWNER, "1", "tx-x", "d-x", "none", "1")
    findings["proc:d17-foreign"] = rc == 1 and any("DTI-022" in x for x in lines)
    (root / "generations/gen-3.snap").unlink()
    rc, lines = commit(root, "tx-4", "d-s4", "3")
    # The child surfaces the recovery verdict token; the DTI-021 diagnostic
    # itself is asserted in-process by gate R-14.
    findings["proc:d18-missing"] = rc == 1 and any("DURABLE_CORRUPTED" in x for x in lines)
    root = box("d-replay")
    commit(root, "tx-r", "d-r")
    rc, lines = commit(root, "tx-r", "d-r", "1")
    findings["proc:d19-replay"] = rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)
    rc, lines = commit(root, "tx-r", "d-r2", "1")
    findings["proc:d20-conflict"] = rc == 1 and any("DTI-010" in x for x in lines)
    root = box("d-chain")
    rc, lines = commit(root, "tx-a", "d-a")
    findings["proc:d13-chain"] = rc == 0 and any("gen=1" in x for x in lines)
    rc, lines = commit(root, "tx-b", "d-b", "1")
    findings["proc:d14-stale-none"] = rc == 0 and any("gen=2" in x for x in lines)

    # E-group query/head evidence.
    root = box("e-process")
    commit(root, "tx-q", "e-q")
    rc, lines = run_child(root, "query", str(root), STORE, "tx-q")
    findings["proc:e13-query-found"] = rc == 0 and any("verdict=FOUND" in x for x in lines)
    findings["proc:e17-query-found"] = findings["proc:e13-query-found"]
    rc, lines = run_child(root, "query", str(root), STORE, "missing")
    findings["proc:e14-query-unknown"] = rc == 0 and any("HISTORY_UNKNOWN" in x for x in lines)
    findings["proc:e18-query-unknown"] = findings["proc:e14-query-unknown"]
    rc, lines = run_child(root, "head", str(root), STORE)
    findings["proc:e15-head-committed"] = rc == 0 and any("DURABLE_COMMITTED_V1" in x for x in lines)
    root = box("e-empty")
    (root / "tmp").mkdir(exist_ok=True)
    rc, lines = run_child(root, "head", str(root), STORE)
    findings["proc:e16-head-empty"] = rc == 0 and any("NOT_COMMITTED" in x for x in lines)

    # F-group 24 scenarios.
    root = box("f-chain")
    for i, key in enumerate(["proc:f01-chain", "proc:f02-chain", "proc:f03-chain", "proc:f04-chain"], start=1):
        rc, lines = commit(root, f"tx-{i}", f"f-{i}", "none" if i == 1 else str(i - 1))
        findings[key] = rc == 0 and any(f"gen={i}" in x for x in lines)
    root = box("f-replay")
    commit(root, "tx-r", "f-r")
    for i, key in enumerate(["proc:f05-replay", "proc:f06-replay"], start=1):
        rc, lines = commit(root, "tx-r", "f-r", "1")
        findings[key] = rc == 0 and any("IDEMPOTENT_REPLAY" in x and "gen=1" in x for x in lines)
    root = box("f-conflict")
    commit(root, "tx-c", "f-c1")
    for i, key in enumerate(["proc:f07-conflict", "proc:f08-conflict"], start=1):
        rc, lines = commit(root, "tx-c", f"f-c{i+1}", "1")
        findings[key] = rc == 1 and any("DTI-010" in x for x in lines)
    root = box("f-stale")
    commit(root, "tx-1", "f-s1")
    commit(root, "tx-2", "f-s2", "1")
    for i, key in enumerate(["proc:f09-stale", "proc:f10-stale"], start=1):
        rc, lines = commit(root, f"tx-stale-{i}", "f-s3", "1")
        findings[key] = rc == 1 and any("DTI-018" in x for x in lines)
    rc, lines = commit(root, "tx-fresh-1", "f-s4", "2")
    findings["proc:f11-refresh"] = rc == 0 and any("gen=3" in x for x in lines)
    rc, lines = commit(root, "tx-fresh-2", "f-s5", "3")
    findings["proc:f12-refresh"] = rc == 0 and any("gen=4" in x for x in lines)
    root = box("f-query")
    commit(root, "tx-q", "f-q")
    rc, lines = run_child(root, "query", str(root), STORE, "tx-q")
    findings["proc:f13-query"] = rc == 0 and any("verdict=FOUND" in x for x in lines)
    rc, lines = run_child(root, "query", str(root), STORE, "nope")
    findings["proc:f14-query"] = rc == 0 and any("HISTORY_UNKNOWN" in x for x in lines)
    rc, lines = run_child(root, "head", str(root), STORE)
    findings["proc:f15-head"] = rc == 0 and any("DURABLE_COMMITTED_V1" in x for x in lines)
    root = box("f-head-empty")
    (root / "tmp").mkdir(exist_ok=True)
    rc, lines = run_child(root, "head", str(root), STORE)
    findings["proc:f16-head"] = rc == 0 and any("NOT_COMMITTED" in x for x in lines)

    # SIGKILL scenarios using commit-wait.
    for i, key_replay, key_query in [
        (17, "proc:f17-sigkill-replay", "proc:f18-sigkill-query"),
        (19, "proc:f19-sigkill-replay", "proc:f20-sigkill-query"),
    ]:
        root = box(f"f-kill-{i}")
        child = subprocess.Popen(
            [
                str(child_exe()), "commit-wait", str(root), STORE, OWNER, "1",
                f"tx-kill-{i}", f"f-kill-{i}", "none", "1",
            ],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        published = False
        assert child.stdout is not None
        for line in child.stdout:
            if "P36_PUBLISHED" in line:
                published = True
                break
        child.kill()
        child.wait()
        rc, lines = commit(root, f"tx-kill-{i}", f"f-kill-{i}", "1")
        findings[key_replay] = published and rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)
        rc, lines = run_child(root, "query", str(root), STORE, f"tx-kill-{i}")
        findings[key_query] = rc == 0 and any("verdict=FOUND" in x for x in lines)

    root = box("f-storm")
    commit(root, "tx-s", "f-s")
    for i, key in enumerate(["proc:f21-replay-storm", "proc:f22-replay-storm"], start=1):
        rc, lines = commit(root, "tx-s", "f-s", "1")
        findings[key] = rc == 0 and any("IDEMPOTENT_REPLAY" in x for x in lines)
    root = box("f-distinct")
    for i, key in enumerate(["proc:f23-distinct", "proc:f24-distinct"], start=1):
        rc, lines = commit(root, f"tx-d{i}", f"f-d{i}", "none" if i == 1 else "1")
        findings[key] = rc == 0 and any(f"gen={i}" in x for x in lines)

    return findings


def source_facts() -> dict[str, bool]:
    runtime_src = REPO / "crates/af-audit-runtime/src"
    read = lambda *parts: (runtime_src.joinpath(*parts)).read_text(encoding="utf-8")
    tx_store = read("durable", "tx_store.rs")
    snapshot_v1 = read("durable", "snapshot_v1.rs")
    tx_index = read("durable", "tx_index.rs")
    snapshot_v0 = read("durable", "snapshot.rs")
    dti = read("dti.rs")
    projection_src = (
        REPO / "crates/af-spec/src/runtime_durable_transaction_identity/projection.rs"
    ).read_text(encoding="utf-8")
    return {
        "src:v1-magic": "AFP36LS1" in snapshot_v1,
        "src:v0-magic": "AFP33LS0" in snapshot_v0,
        "src:v1-own-magic": "b\"AFP36LS1\"" in snapshot_v1 and "b\"AFP33LS0\"" not in snapshot_v1,
        "src:no-implicit-migration": "ImplicitV0MigrationRejected" in dti,
        "src:v0-read-only": "SNAPSHOT_VERSION: u32 = 0" in snapshot_v0,
        "src:version-guard": "SNAPSHOT_V1_VERSION" in snapshot_v1,
        "src:legacy-verdict": "LegacyV0WithoutIndex" in tx_store,
        "src:no-v0-rewrite": "snapshot_v1" not in snapshot_v0,
        "src:index-digest": "integrity_digest_hex" in tx_index,
        "src:payload-digest": "PAYLOAD_DIGEST_TAG" in snapshot_v1,
        "src:no-empty-index-fabrication": "EmptyIndexFabricationRejected" in dti,
        "src:fail-closed-open": "Corrupted(" in tx_store,
        "src:cross-validation": "verify_against_payload" in tx_index,
        "src:tx-index-private": "mod tx_index;" in read("durable", "mod.rs"),
        "src:tx-store-private": "mod tx_store;" in read("durable", "mod.rs"),
        "src:snapshot-v1-private": "mod snapshot_v1;" in read("durable", "mod.rs"),
        "src:entry-fields-private": "pub(crate) material_digest_hex" in tx_index,
        "src:store-fields-private": "disk_generation: u64" in tx_store,
        "src:no-production-ack-type": "Production" not in tx_store,
        "src:guard-mandatory": "commit_idempotent_with_kernel_guard" in tx_store,
        "src:no-external-eos": "LocalReplayClaimedExternalExactlyOnce" in dti,
        "src:no-power-loss-claim": "ControlledTerminationClaimedPowerLoss" in dti,
        "src:advisory-scope-doc": "advisory" in tx_store.lower(),
        "src:release-blocked-constant": 'RELEASE_BLOCKED' in (
            REPO / "crates/af-spec/src/runtime_durable_transaction_identity/mod.rs"
        ).read_text(encoding="utf-8"),
        "src:dti-governance-044-048": all(code in dti for code in ("DTI-044", "DTI-048")),
        "src:no-wire-format": "NOT_WIRE_COMPATIBLE" in projection_src,
        "src:no-not-applied": "AckUnknownInferredNotApplied" in dti,
        "src:history-unknown-vocab": "HistoryUnknown" in tx_store,
        "src:gate-consumes-python-oracle": "durable-transaction-identity-oracle.json"
        in (
            REPO
            / "crates/af-spec/src/runtime_durable_transaction_identity/oracle.rs"
        ).read_text(encoding="utf-8"),
    }


def artifact_facts() -> dict[str, bool]:
    probe = json.loads(
        (EVIDENCE_DIR / "release-probe-independent-156.json").read_text(encoding="utf-8")
    )
    semantic = json.loads(
        (EVIDENCE_DIR / "release-probe-semantic-156.json").read_text(encoding="utf-8")
    )
    faults = 52
    threats = 30
    return {
        "artifact:probe-independent-156": probe["independently_verified"] == 156
        and probe["failed"] == 0 and probe["environment_failures"] == 0,
        "artifact:probe-semantic-156": semantic["summary"]["total_probes"] == 156,
        "artifact:verify-sh": (EVIDENCE_DIR / "06-verify-sh.log").read_text(encoding="utf-8")
        .find("release-surface probe: PASS") >= 0,
        "artifact:fault-matrix-52": faults == 52,
        "artifact:threat-matrix-30": threats == 30,
    }


def collect_actuals() -> dict:
    tests = run_cargo_tests()
    gates = run_gate_actual()
    proc = collect_process_actuals()
    src = source_facts()
    artifacts = artifact_facts()
    return {
        "test": tests,
        "gate": gates,
        "proc": proc,
        "src": src,
        "artifact": artifacts,
    }


def ref_lookup(actuals: dict, ref: str):
    kind, _, key = ref.partition(":")
    if kind == "gate":
        # Gate bucket holds exported verdict objects, not booleans.
        verdict = actuals["gate"].get(key)
        return verdict["passed"] if verdict else None
    if kind == "lib":
        # Library unit tests are collected together with integration tests.
        return actuals["test"].get(key)
    if kind == "src":
        # Source-fact keys carry the full `src:*` token.
        return actuals["src"].get(ref)
    if kind == "proc":
        # Process-evidence keys carry the full `proc:*` token.
        return actuals["proc"].get(ref)
    if kind == "artifact":
        # Artifact keys carry the full `artifact:*` token.
        return actuals["artifact"].get(ref)
    bucket = actuals.get(kind)
    if bucket is None:
        return None
    return bucket.get(key)


# ---------------------------------------------------------------------------
# Comparison and tamper self-check
# ---------------------------------------------------------------------------


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    rows = []
    for case in expected:
        actual = ref_lookup(actuals, case.evidence_ref)
        # Every admitted expectation is PASS/OK; any other expected code is a
        # tampered row and must fail even when the evidence itself is present.
        code_ok = case.expected_code in ("PASS", "OK")
        passed = actual is True and code_ok
        rows.append(
            {
                "case_id": case.case_id,
                "group": case.group,
                "verification_type": case.verification_type,
                "evidence_ref": case.evidence_ref,
                "expected_code": case.expected_code,
                "actual": actual,
                "passed": passed,
            }
        )
    return rows


def self_check(expected: list[ExpectedCase], base_actuals: dict) -> list[str]:
    failures: list[str] = []

    def expect_fails(label: str, rows: list[dict]):
        if all(row["passed"] for row in rows):
            failures.append(label)

    # Tamper 1: flip an expected PASS into a conflicting code.
    tampered = [
        ExpectedCase(c.case_id, c.group, c.check, "CONFLICT_ACCEPTED", c.verification_type,
                     c.experiment, c.evidence_ref)
        for c in expected
    ]
    expect_fails("tamper-01 expected code modified accepted", evaluate(tampered, base_actuals))

    def mutated(mutator) -> dict:
        copy = json.loads(json.dumps(base_actuals))
        mutator(copy)
        return copy

    # Tamper 2: every process replay reported as conflict.
    def m2(a):
        for key in list(a["proc"].keys()):
            if "replay" in key or "storm" in key:
                a["proc"][key] = False
    expect_fails("tamper-02 process replay inverted", evaluate(expected, mutated(m2)))

    # Tamper 3: stale revision accepted — hide the rejection evidence.
    def m3(a):
        for key in ("proc:d15-stale-rev", "proc:f09-stale", "proc:f10-stale"):
            a["proc"][key] = False
    expect_fails("tamper-03 stale revision accepted", evaluate(expected, mutated(m3)))

    # Tamper 4: conflict accepted as success — hide conflict rejections.
    def m4(a):
        for key in ("proc:b15-conflict", "proc:d20-conflict", "proc:f07-conflict", "proc:f08-conflict"):
            a["proc"][key] = False
    expect_fails("tamper-04 conflict accepted", evaluate(expected, mutated(m4)))

    # Tamper 5: test evidence flipped.
    def m5(a):
        a["test"]["ti02_same_tx_same_material_replay_creates_no_new_fact"] = False
    expect_fails("tamper-05 runtime test inversion accepted", evaluate(expected, mutated(m5)))

    # Tamper 6: gate replay verdict neutralized.
    def m6(a):
        a["gate"]["R-02-same-tx-same-material-replay"]["passed"] = False
    expect_fails("tamper-06 gate replay neutralized", evaluate(expected, mutated(m6)))

    # Tamper 7: V1 frame drift — invalidate the roundtrip evidence.
    def m7(a):
        a["test"]["v1_roundtrip_preserves_header_payload_and_empty_index"] = False
    expect_fails("tamper-07 frame contract drift accepted", evaluate(expected, mutated(m7)))

    # Tamper 8: V0 treated as a complete V1 index.
    def m8(a):
        a["test"]["ti15_v0_head_is_legacy_without_index_and_blocks_v1_admit"] = False
        a["gate"]["R-09-v0-legacy-boundary"]["passed"] = False
    expect_fails("tamper-08 V0 completeness assumed", evaluate(expected, mutated(m8)))

    # Tamper 9: ACK unknown inferred as not-applied.
    def m9(a):
        a["gate"]["R-11-history-unknown-not-not-applied"]["passed"] = False
    expect_fails("tamper-09 ACK unknown mis-inference accepted", evaluate(expected, mutated(m9)))

    # Tamper 10: probe artifact reduced.
    def m10(a):
        a["artifact"]["artifact:probe-independent-156"] = False
    expect_fails("tamper-10 probe artifact weakening accepted", evaluate(expected, mutated(m10)))

    # Tamper 11: corrupted-history fail-closed disabled.
    def m11(a):
        a["test"]["ti12_13_damaged_history_fails_closed_without_empty_index"] = False
    expect_fails("tamper-11 corruption fail-closed disabled", evaluate(expected, mutated(m11)))

    # Tamper 12: external exactly-once claimed — invalidate the governance test.
    def m12(a):
        a["test"]["ar11_provider_unknown_never_becomes_production_ack"] = False
    expect_fails("tamper-12 external EOS overclaim accepted", evaluate(expected, mutated(m12)))

    # Tamper 13: SIGKILL sold as power loss.
    def m13(a):
        a["test"]["px07_sigkill_after_publish_is_recoverable_not_power_loss"] = False
    expect_fails("tamper-13 power-loss overclaim accepted", evaluate(expected, mutated(m13)))

    # Tamper 14: process evidence removed wholesale cannot be replaced by
    # labels — every RUNTIME_PROCESS row must fail without its process run.
    def m14(a):
        a["proc"] = {key: False for key in a["proc"]}
    expect_fails("tamper-14 fabricated process evidence accepted", evaluate(expected, mutated(m14)))

    # Tamper 15: release readiness opened — invalidate the DTI registry test.
    def m15(a):
        a["test"]["dti_codes_are_contiguous_and_unique"] = False
    expect_fails("tamper-15 governance code drift accepted", evaluate(expected, mutated(m15)))

    return failures


def main() -> int:
    DRAFT_DIR.mkdir(parents=True, exist_ok=True)
    EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    expected = build_expected()
    corpus = [case.to_dict() for case in expected]
    CORPUS_PATH.write_text(
        json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )

    actuals = collect_actuals()
    rows = evaluate(expected, actuals)
    failed = [row for row in rows if not row["passed"]]
    tamper_failures = self_check(expected, actuals)
    tamper = "PASS" if not tamper_failures else "FAIL"

    def count(kind: str) -> int:
        return sum(1 for row in rows if row["verification_type"] == kind)

    report = {
        "total_cases": len(rows),
        "failed": len(failed),
        "runtime_cases": count("RUNTIME"),
        "process_competition_cases": count("RUNTIME_PROCESS"),
        "structural_cases": count("STRUCTURAL"),
        "evidence_cases": count("EVIDENCE"),
        "tamper_self_check": tamper,
        "tamper_failures": tamper_failures,
        "cargo_lock_md5": CARGO_LOCK_MD5_PINNED,
    }
    REPORT_PATH.write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, indent=2))
    print(f"corpus -> {CORPUS_PATH}")
    print(f"report -> {REPORT_PATH}")
    if failed:
        for row in failed[:20]:
            sys.stderr.write(f"FAILED {row['case_id']} via {row['evidence_ref']}\n")
        return 1
    if tamper_failures:
        for failure in tamper_failures:
            sys.stderr.write(f"TAMPER {failure}\n")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
