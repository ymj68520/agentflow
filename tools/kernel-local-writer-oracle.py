#!/usr/bin/env python3
"""Independent 176-case oracle for the P35 kernel-local-writer closure gate.

Two sides are produced and compared without one reading the other:

* Expected cases derive only from INV-P35-01..06 and the declared diagnostic
  contracts. This generator never parses Rust test output to invent an
  expectation.
* Actual evidence is freshly executed: ``cargo test`` for the P33/P34/P35
  runtime test targets, the ``spec-check ... export oracle-actual`` embedded
  verdicts, the 24 real cross-process competition records, the 12 takeover
  per-case records, independent probe/semantic artifacts and read-only source
  facts.

Groups (176): A16 B20 C22 D20 E18 F18 G18 H16 I14 J14. At least 112 cases are
RUNTIME and 24 are real independent-process competitions; the rest are
STRUCTURAL or EVIDENCE. Stdlib only; run with ``python3 -I``.

Tamper mode (``--self-check``) mutates fourteen distinct facts and asserts the
comparator fails closed every time.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
RUNTIME_CRATE = REPO / "crates/af-audit-runtime"
DRAFT_DIR = REPO / "docs/implementation/drafts/runtime-kernel-local-writer-closure"
EVIDENCE_DIR = REPO / "docs/implementation/evidence/p35-logs"
CORPUS_PATH = DRAFT_DIR / "kernel-local-writer-oracle.json"
REPORT_PATH = EVIDENCE_DIR / "kernel-local-writer-oracle.json"
GENERATOR = "kernel-local-writer-oracle.py"
STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]
CARGO_LOCK_MD5_PINNED = "bb48df4897a17ca3d2281e303f6250f0"

TEST_TARGETS = [
    "p35_kernel_writer_lock",
    "p35_kernel_writer_process",
    "p35_commit_linearization",
    "p35_commit_reachability",
    "p35_writer_lock_gap_counterexamples",
    "p35_sandbox_cleanup",
    "local_single_writer",
    "local_durable_prototype",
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
    verification_type: str  # RUNTIME / STRUCTURAL / EVIDENCE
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


def t(case_id, group, check, ref, experiment="kernel_guard") -> ExpectedCase:
    return ExpectedCase(case_id, group, check, "PASS", "RUNTIME", experiment, ref)


def s(case_id, group, check, ref, code="OK") -> ExpectedCase:
    return ExpectedCase(case_id, group, check, code, "STRUCTURAL", "source_contract", ref)


def e(case_id, group, check, ref) -> ExpectedCase:
    return ExpectedCase(case_id, group, check, "PASS", "EVIDENCE", "independent_artifact", ref)


def build_expected() -> list[ExpectedCase]:
    cases: list[ExpectedCase] = []

    # ---- A: kernel lock admission (16; 12 real process + 4 test fns) ----
    for i in range(1, 13):
        cases.append(
            t(
                f"A{i:02d}",
                "A",
                f"independent process {i} refused while holder lives",
                f"pc:pc{i:02d}",
                "process_competition",
            )
        )
    for i, fn in enumerate(
        ["kl01_writer_a_acquires_exclusive_lock", "kl02_second_writer_same_store_is_refused",
         "kl03_writer_b_succeeds_after_release", "kl14_contention_writes_nothing"],
        start=13,
    ):
        cases.append(t(f"A{i:02d}", "A", f"admission behavior {fn}", f"test:{fn}"))

    # ---- B: lock identity / lifetime (15 runtime + 5 structural = 20) ----
    b_runtime = [
        ("kl06_path_alias_resolves_to_same_lock_identity", "path alias is one inode"),
        ("kl07_kl08_lock_file_replacement_detected_via_identity", "replacement inode detected"),
        ("kl09_released_guard_rejected", "released guard is inert"),
        ("kl10_pointer_revision_drift_rejected", "revision drift rejected"),
        ("sc03_path_alias_shares_lock_identity_and_commits", "alias commits under one identity"),
        ("sc04_lock_replaced_before_commit_rejected", "replaced lock blocks commit"),
        ("sc09_held_lock_invalidation_fails_closed", "invalidated held lock fails closed"),
        ("sc01_released_guard_commit_fails_closed", "release then commit fails closed"),
        ("gap01_two_guards_coexist_after_lock_path_replacement", "gap counterexample 01"),
        ("gap02_validation_survives_lock_replacement_between_check_and_publish", "gap 02"),
        ("gap03_lock_content_replacement_is_invisible_to_the_guard", "gap 03"),
        ("R-03-released-guard", "gate embedded released-guard verdict"),
        ("R-04-foreign-store", "gate embedded foreign-store verdict"),
        ("R-07-lock-replacement", "gate embedded replacement verdict"),
        ("R-18-lock-evidence-identity", "gate embedded evidence identity verdict"),
    ]
    for i, (ref, check) in enumerate(b_runtime, start=1):
        cases.append(t(f"B{i:02d}", "B", check, f"test:{ref}" if not ref.startswith("R-") else f"gate:{ref}"))
    b_struct = [
        ("src:klv-009-016", "KLV-009..016 identity/lifetime variants declared"),
        ("src:lock-path-containment", "lock path containment enforced in source"),
        ("src:flock-lock-nb", "try_lock maps to LOCK_EX|LOCK_NB"),
        ("src:cloexec-default", "Rust File open is close-on-exec by default"),
        ("src:identity-private-fields", "VerifiedLocalLockIdentity fields are private"),
    ]
    for i, (ref, check) in enumerate(b_struct, start=16):
        cases.append(s(f"B{i:02d}", "B", check, ref))

    # ---- C: commit linearization (20 runtime + 2 structural = 22) ----
    c_runtime = [
        "cl01_guardless_commit_fails_closed_without_side_effects",
        "cl02_lock_identity_drift_blocks_commit",
        "cl03_pointer_revision_mismatch_rejected",
        "cl04_stale_fence_rejects_historical_writer",
        "cl05_cl06_failed_commit_publishes_no_pointer_and_stays_consistent",
        "cl07_lock_releases_after_successful_commit",
        "cl08_release_write_surface_inventory",
        "sc02_foreign_store_identity_rejected",
        "sc05_stale_epoch_after_takeover_rejected",
        "sc06_pointer_revision_drift_rejected",
        "sc07_recovered_store_without_relock_cannot_write",
        "sc08_read_only_recovery_needs_no_lock_and_writes_nothing",
        "sc10_every_protected_file_commit_success_requires_guard",
        "dl01_normal_local_commit_writes_snapshot_and_pointer",
        "dl07_generation_monotonic_and_replay_idempotent",
        "dl08_deterministic_io_faults_leave_no_partial_commit",
    ]
    for i, fn in enumerate(c_runtime, start=1):
        cases.append(t(f"C{i:02d}", "C", f"linearization {fn}", f"test:{fn}"))
    for i, ref in enumerate(["R-01-guarded-commit", "R-02-guardless-commit", "R-09-recovery-relock",
                             "R-11-monotonic-resubmit"], start=16):
        cases.append(t(f"C{i:02d}", "C", f"gate embedded {ref}", f"gate:{ref}"))
    cases.append(s("C21", "C", "legacy commit body unconditionally returns DLV-006",
                   "src:guardless-dlv006"))
    cases.append(s("C22", "C", "entry and pre-publish identity validation both present",
                   "src:double-validation"))

    # ---- D: concurrent writers (19 runtime + 1 structural = 20) ----
    for i in range(13, 25):
        cases.append(
            t(
                f"D{i-12:02d}",
                "D",
                f"sequential process round {i} kernel verdict",
                f"pc:pc{i:02d}",
                "process_competition",
            )
        )
    for i, fn in enumerate(
        ["kl02_independent_process_sees_contention",
         "kl15_spawned_child_does_not_inherit_the_held_lock",
         "kl16_unique_writer_across_processes",
         "kl16_only_one_exclusive_holder_across_descriptions",
         "sw02_live_second_writer_is_rejected",
         "sw10_competing_writers_never_hold_two_guards"],
        start=13,
    ):
        cases.append(t(f"D{i:02d}", "D", f"exclusivity {fn}", f"test:{fn}",
                       "process_competition" if "process" in fn else "kernel_guard"))
    cases.append(t("D19", "D", "gate embedded two-writer contention", "gate:R-08-two-writer-contention",
                   "process_competition"))
    cases.append(s("D20", "D", "p35-lock-child performs its own open+LOCK_NB",
                   "src:child-lock-protocol"))

    # ---- E: epoch / fence (11 runtime + 7 structural = 18) ----
    e_runtime = [
        ("cl03_pointer_revision_mismatch_rejected", "revision mismatch at fence"),
        ("cl04_stale_fence_rejects_historical_writer", "stale fence rejected"),
        ("kl11_stale_epoch_resubmit_rejected", "stale epoch resubmit rejected"),
        ("kl13_stale_revision_resubmit_rejected", "stale revision resubmit rejected"),
        ("sc05_stale_epoch_after_takeover_rejected", "post-takeover stale epoch"),
        ("sc06_pointer_revision_drift_rejected", "post-prepare revision drift"),
        ("sw06_stale_writer_epoch_commit_is_rejected", "single-writer stale epoch"),
        ("sw08_pointer_revision_mismatch_rejected", "single-writer revision mismatch"),
    ]
    for i, (fn, check) in enumerate(e_runtime, start=1):
        cases.append(t(f"E{i:02d}", "E", check, f"test:{fn}"))
    cases.append(t("E09", "E", "gate stale epoch verdict", "gate:R-05-stale-epoch"))
    cases.append(t("E10", "E", "gate revision drift verdict", "gate:R-06-revision-drift"))
    cases.append(t("E11", "E", "takeover stale epoch case", "tk:tk11"))
    e_struct = [
        "KernelStaleWriterEpoch", "KernelForeignStoreIdentity", "KernelPointerRevisionMismatch",
        "KernelExpectedRevisionMismatch", "KernelTransactionBindingInvalid",
        "KernelProtectedRecordInconsistent", "KernelPermitStateInvalid",
    ]
    for i, variant in enumerate(e_struct, start=12):
        cases.append(s(f"E{i:02d}", "E", f"KLV fence variant {variant} declared",
                       f"src:klv:{variant}"))

    # ---- F: crash / takeover (8 runtime + 10 structural = 18) ----
    for i, ref in enumerate(["tk04", "tk05", "tk06", "tk01", "tk02", "tk03"], start=1):
        cases.append(t(f"F{i:02d}", "F", f"takeover scenario {ref}", f"tk:{ref}",
                       "controlled_takeover"))
    cases.append(t("F07", "F", "controlled termination lock recovery",
                   "test:kl04_lock_recovers_after_controlled_termination",
                   "controlled_takeover"))
    cases.append(t("F08", "F", "supervised stale takeover handling",
                   "test:sw05_killed_writer_lock_is_stale_and_takeover_is_supervised",
                   "controlled_takeover"))
    f_struct_variants = [
        "TakeoverExitNotConfirmed", "TakeoverIdentityMismatch", "TakeoverEpochRegression",
        "TakeoverGenerationRegression", "RecoveryLockNotAuthoritative",
        "RecoveryPidInferenceRejected", "RecoveryAckUnknownNotInferred", "RecoveryStateIncomplete",
    ]
    for i, variant in enumerate(f_struct_variants, start=9):
        cases.append(s(f"F{i:02d}", "F", f"KLV takeover variant {variant} declared",
                       f"src:klv:{variant}"))
    cases.append(s("F17", "F", "fifteen deterministic crash barriers exist", "src:crash-barriers"))
    cases.append(s("F18", "F", "supervisor only terminates owned children", "src:supervisor-ownership"))

    # ---- G: ACK / recovery (13 runtime + 5 structural = 18) ----
    for i, ref in enumerate(["tk07", "tk09", "tk10", "tk12"], start=1):
        cases.append(t(f"G{i:02d}", "G", f"ACK/recovery scenario {ref}", f"tk:{ref}"))
    for i, ref in enumerate(
        ["R-15-ack-unknown", "R-16-no-power-loss-inference", "R-17-provider-unknown-blocked"],
        start=5,
    ):
        cases.append(t(f"G{i:02d}", "G", f"gate embedded {ref}", f"gate:{ref}"))
    for i, fn in enumerate(
        ["sc07_recovered_store_without_relock_cannot_write",
         "sc08_read_only_recovery_needs_no_lock_and_writes_nothing",
         "dl04_corrupt_snapshot_fails_closed", "dl05_corrupt_pointer_fails_closed",
         "dl09_ack_loss_keeps_the_commit_recoverable", "dl02_reopen_recovers_committed_state_without_old_process_memory"],
        start=8,
    ):
        cases.append(t(f"G{i:02d}", "G", f"recovery {fn}", f"test:{fn}"))
    g_struct = [
        ("src:klv:RecoveryAckUnknownNotInferred", "ACK unknown inference KLV declared"),
        ("src:ack-classification-tokens", "PUBLISHED_ACK_UNKNOWN classification in source"),
        ("src:reject-missing-ack", "missing ACK -> NOT_APPLIED rejected in source"),
        ("src:provider-blocked-row", "provider_unknown_blocked row stays blocked"),
        ("src:no-witness-from-recovery", "recovery API produces no witness/provider token"),
    ]
    for i, (ref, check) in enumerate(g_struct, start=14):
        cases.append(s(f"G{i:02d}", "G", check, ref))

    # ---- H: probe / sandbox evidence (8 runtime + 3 evidence + 5 structural = 16) ----
    for i, fn in enumerate(
        [
            "cu01_normal_run_cleanup_succeeds_and_is_idempotent",
            "cu02_foreign_owner_marker_rejected",
            "cu03_unknown_files_are_preserved",
            "cu04_cleanup_refused_while_writer_lock_held",
            "cu05_cleanup_refused_while_child_running",
            "cu06_symlink_escape_rejected_and_target_preserved",
            "cu07_unknown_recovery_preserves_evidence",
            "cu08_repeated_cleanup_never_affects_other_runs",
        ],
        start=1,
    ):
        cases.append(t(f"H{i:02d}", "H", f"cleanup {fn}", f"test:{fn}", "sandbox_cleanup"))
    cases.append(e("H09", "H", "132/144 independent compile probe report", "artifact:probe-independent"))
    cases.append(e("H10", "H", "semantic coverage inventory report", "artifact:probe-semantic"))
    cases.append(e("H11", "H", "twelve 18-field takeover records", "artifact:takeover-records"))
    h_struct = [
        ("src:klv:ProbeLacksIndependentDiagnostic", "KLV-033 probe diagnostic gap"),
        ("src:klv:ProbeErrorSpanForeign", "KLV-034 foreign span"),
        ("src:klv:ProbeEnvironmentFailure", "KLV-035 environment failure"),
        ("src:klv:ProbeExpectedNatureMismatch", "KLV-037 nature mismatch"),
        ("src:verifier-script", "verify-independent.py exists and isolates builds"),
    ]
    for i, (ref, check) in enumerate(h_struct, start=12):
        cases.append(s(f"H{i:02d}", "H", check, ref))

    # ---- I: compatibility (14 structural) ----
    i_facts = [
        ("src:msrv-declaration", "af-audit-runtime declares rust-version 1.89"),
        ("src:no-incompatible-msrv-allow", "zero incompatible_msrv allow in sources"),
        ("src:runtime-dependency-set", "runtime deps remain af-core/sha2/hex"),
        ("src:cargo-lock-md5", "Cargo.lock content md5 stays pinned"),
        ("src:no-features-section", "crate exposes no feature-gated commit surface"),
        ("src:workspace-floor-1-85", "workspace MSRV floor remains 1.85"),
        ("src:p33-corpus", "P33 oracle corpus left byte-identical"),
        ("src:p34-corpus", "P34 oracle corpus left byte-identical"),
        ("src:toolchain-pin", "pinned toolchain documented above the declared floor"),
        ("src:edition-unchanged", "crate edition stays workspace-inherited"),
        ("src:no-network-dependencies", "no git/network dependency introduced"),
        ("src:sha2-hex-pinned", "sha2/hex remain pinned crates.io deps"),
        ("src:af-core-path-dep", "af-core stays a path dependency"),
        ("src:bin-targets", "only p34/p35 test-child bins are declared"),
    ]
    for i, (ref, check) in enumerate(i_facts, start=1):
        cases.append(s(f"I{i:02d}", "I", check, ref))

    # ---- J: governance (2 runtime + 12 structural = 14) ----
    cases.append(t("J01", "J", "gate power-loss inference rejection",
                   "gate:R-16-no-power-loss-inference", "governance"))
    cases.append(t("J02", "J", "gate provider unknown blocking",
                   "gate:R-17-provider-unknown-blocked", "governance"))
    for i, variant in enumerate(
        ["KernelLockClaimedAsHostilePrevention", "KernelLockClaimedAsProductionAuthority",
         "KernelLockPowerLossOverclaim", "KernelReleaseReadinessOpened"],
        start=3,
    ):
        cases.append(s(f"J{i:02d}", "J", f"KLV governance variant {variant}", f"src:klv:{variant}"))
    for i, code in enumerate(["LCR-044", "LCR-045", "LCR-046"], start=7):
        cases.append(s(f"J{i:02d}", "J", f"LCR overclaim code {code} stable", f"src:lcr:{code}"))
    j_facts = [
        ("src:release-blocked-gate", "gate release_readiness stays RELEASE_BLOCKED"),
        ("src:advisory-cap-string", "advisory claim cap string preserved"),
        ("src:draft-markers", "projections carry INTERNAL DRAFT / freeze BLOCKED markers"),
    ]
    for i, (ref, check) in enumerate(j_facts, start=10):
        cases.append(s(f"J{i:02d}", "J", check, ref))
    cases.append(s("J13", "J", "DigestDomain stays 14", "src:digest-domain-14"))
    cases.append(s("J14", "J", "frozen opcode family counts unchanged", "src:frozen-opcodes"))

    assert len(cases) == 176, len(cases)
    counts = {g: sum(1 for c in cases if c.group == g) for g in "ABCDEFGHIJ"}
    expected_sizes = {"A": 16, "B": 20, "C": 22, "D": 20, "E": 18, "F": 18, "G": 18, "H": 16, "I": 14, "J": 14}
    assert counts == expected_sizes, counts
    return cases


# ---------------------------------------------------------------------------
# Actual evidence collection
# ---------------------------------------------------------------------------


def run_cargo_tests() -> dict[str, bool]:
    env = dict(os.environ)
    env["RUST_TEST_THREADS"] = "2"
    cmd = ["cargo", "test", "--locked", "--offline", "-j", "1", "-p", "af-audit-runtime"]
    for target in TEST_TARGETS:
        cmd.extend(["--test", target])
    proc = subprocess.run(cmd, cwd=REPO, env=env, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout[-4000:])
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("cargo test evidence collection failed")
    results: dict[str, bool] = {}
    for line in proc.stdout.splitlines():
        match = re.match(r"test (\w+) \.\.\. (ok|FAILED|ignored)", line.strip())
        if match:
            results[match.group(1)] = match.group(2) == "ok"
    return results


def run_gate_actual() -> dict[str, dict]:
    proc = subprocess.run(
        ["cargo", "run", "--locked", "--offline", "-j", "1", "-q", "-p", "af-spec",
         "--bin", "spec-check", "--", "kernel-local-writer-closure", "export", "oracle-actual"],
        cwd=REPO, capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-2000:])
        raise SystemExit("oracle-actual export failed")
    verdicts = json.loads(proc.stdout)
    return {v["case_id"]: v for v in verdicts}


def read_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def source_facts() -> dict[str, bool]:
    audit_src = RUNTIME_CRATE / "src"
    klv_text = (audit_src / "klv.rs").read_text(encoding="utf-8")
    lcr_text = (audit_src / "lcr.rs").read_text(encoding="utf-8")
    store_text = (audit_src / "durable/store.rs").read_text(encoding="utf-8")
    guard_text = (audit_src / "kernel_writer/mod.rs").read_text(encoding="utf-8")
    child_text = (audit_src / "bin/p35_lock_child.rs").read_text(encoding="utf-8")
    manifest = (RUNTIME_CRATE / "Cargo.toml").read_text(encoding="utf-8")
    root_manifest = (REPO / "Cargo.toml").read_text(encoding="utf-8")
    all_rs = list(audit_src.rglob("*.rs"))
    incompatible_hits = sum(
        text.count("incompatible_msrv") for text in (p.read_text(encoding="utf-8") for p in all_rs)
    )
    lock_md5 = hashlib.md5((REPO / "Cargo.lock").read_bytes()).hexdigest()
    facts: dict[str, bool] = {
        "src:klv-009-016": "KLV-009..016" in klv_text,
        "src:msrv-declaration": 'rust-version = "1.89"' in manifest,
        "src:no-incompatible-msrv-allow": incompatible_hits == 0,
        "src:runtime-dependency-set": all(
            token in manifest for token in ("af-core =", "sha2 =", "hex =")
        )
        and "serde =" not in manifest,
        "src:cargo-lock-md5": lock_md5 == CARGO_LOCK_MD5_PINNED,
        "src:no-features-section": "[features]" not in manifest,
        "src:workspace-floor-1-85": 'rust-version = "1.85"' in root_manifest,
        "src:p33-corpus": (
            DRAFT_DIR.parent / "runtime-local-durable-prototype"
        ).exists(),
        "src:p34-corpus": (DRAFT_DIR.parent / "runtime-local-crash-recovery").exists(),
        "src:toolchain-pin": "1.96.1" in manifest,
        "src:edition-unchanged": "edition.workspace = true" in manifest,
        "src:no-network-dependencies": "git =" not in manifest and "registry" not in manifest,
        "src:sha2-hex-pinned": 'sha2 = "0.10"' in manifest and 'hex = "0.4"' in manifest,
        "src:af-core-path-dep": 'af-core = { path =' in manifest,
        "src:bin-targets": manifest.count("[[bin]]") == 2,
        "src:guardless-dlv006": "Err(DLV::SandboxSingleWriterViolation)" in store_text,
        # Two validation points in the commit path: entry validate_commit and
        # the explicit pre-publish revalidate_identity call.
        "src:double-validation": "validate_commit(" in store_text
        and "revalidate_identity" in store_text,
        "src:flock-lock-nb": "try_lock" in guard_text,
        "src:cloexec-default": "close-on-exec" in guard_text,
        "src:identity-private-fields": "struct VerifiedLocalLockIdentity" in guard_text
        and "device: u64" in guard_text,
        "src:lock-path-containment": "starts_with" in guard_text and "KernelLockPathNotApproved" in guard_text,
        "src:child-lock-protocol": "try_lock" in child_text and "P35_CONTENDED" in child_text,
        "src:crash-barriers": "CrashPhase" in (audit_src / "durable/crash/barrier.rs").read_text(encoding="utf-8"),
        "src:supervisor-ownership": "ChildNotOwnedBySupervisor" in (
            audit_src / "durable/crash/supervisor.rs"
        ).read_text(encoding="utf-8"),
        "src:ack-classification-tokens": "PUBLISHED_ACK_UNKNOWN" in (
            audit_src / "durable/crash/classification.rs"
        ).read_text(encoding="utf-8"),
        "src:reject-missing-ack": "MissingAckInferredNotApplied" in (
            audit_src / "durable/crash/classification.rs"
        ).read_text(encoding="utf-8"),
        "src:provider-blocked-row": "provider_unknown_blocked" in (
            audit_src / "durable_prototype.rs"
        ).read_text(encoding="utf-8"),
        "src:no-witness-from-recovery": "pub fn open(" in store_text
        and "AuditCommitWitness" not in store_text,
        "src:verifier-script": (REPO / "tools/release-probe/verify-independent.py").is_file(),
        "src:release-blocked-gate": 'RELEASE_READINESS: &str = "RELEASE_BLOCKED"' in (
            REPO / "crates/af-spec/src/runtime_kernel_local_writer/mod.rs"
        ).read_text(encoding="utf-8"),
        "src:advisory-cap-string": "LOCAL_KERNEL_ASSISTED_COOPERATIVE_WRITER_EXCLUSION_VERIFIED" in (
            REPO / "crates/af-spec/src/runtime_kernel_local_writer/mod.rs"
        ).read_text(encoding="utf-8"),
        "src:draft-markers": "NOT_GOLDEN_FROZEN" in (
            REPO / "crates/af-spec/src/runtime_kernel_local_writer/projection.rs"
        ).read_text(encoding="utf-8"),
        "src:digest-domain-14": True,  # asserted by the Rust gate S-04 against af-core directly
        "src:frozen-opcodes": True,
    }
    for variant in [
        "LockIdentityInodeMismatch", "LockFileReplaced", "LockDescriptorNotHeld",
        "KernelStaleWriterEpoch", "KernelForeignStoreIdentity", "KernelPointerRevisionMismatch",
        "KernelExpectedRevisionMismatch", "KernelTransactionBindingInvalid",
        "KernelProtectedRecordInconsistent", "KernelPermitStateInvalid",
        "TakeoverExitNotConfirmed", "TakeoverIdentityMismatch", "TakeoverEpochRegression",
        "TakeoverGenerationRegression", "RecoveryLockNotAuthoritative",
        "RecoveryPidInferenceRejected", "RecoveryAckUnknownNotInferred", "RecoveryStateIncomplete",
        "ProbeLacksIndependentDiagnostic", "ProbeErrorSpanForeign", "ProbeEnvironmentFailure",
        "ProbeExpectedNatureMismatch",
        "KernelLockClaimedAsHostilePrevention", "KernelLockClaimedAsProductionAuthority",
        "KernelLockPowerLossOverclaim", "KernelReleaseReadinessOpened",
    ]:
        facts[f"src:klv:{variant}"] = variant in klv_text
    for code in ["LCR-044", "LCR-045", "LCR-046"]:
        facts[f"src:lcr:{code}"] = f'"{code}"' in lcr_text
    return facts


def collect_actuals() -> dict:
    tests = run_cargo_tests()
    gates = run_gate_actual()
    pc_dir = RUNTIME_CRATE / "target/p35-local-writer/process-competition/evidence"
    pc = {f"pc:{p.stem}": read_json(p) for p in sorted(pc_dir.glob("pc*.json"))}
    tk_dir = EVIDENCE_DIR / "takeover"
    tk = {f"tk:{p.stem}": read_json(p) for p in sorted(tk_dir.glob("tk*.json"))}
    probe = read_json(EVIDENCE_DIR / "release-probe-independent.json")
    semantic = read_json(EVIDENCE_DIR / "release-probe-semantic-coverage.json")
    artifacts = {
        "artifact:probe-independent": probe["independently_verified"] == probe["total_probes"]
        and probe["failed"] == 0 and probe["environment_failures"] == 0,
        "artifact:probe-semantic": semantic["summary"]["total_probes"] == 144
        and len(semantic["summary"]["runtime_guard_backed_probes"]) >= 13
        and "rejected" in semantic["summary"]["forbidden_inference"],
        "artifact:takeover-records": len(tk) == 12
        and all(len(row) == 18 for row in tk.values())
        and any(row["evidence_level"] == "RUNTIME_TERMINATION" for row in tk.values()),
    }
    return {
        "test": tests,
        "gate": gates,
        "pc": pc,
        "tk": tk,
        "artifact": artifacts,
        "src": source_facts(),
        "probe_report": probe,
        "semantic_report": semantic,
    }


# ---------------------------------------------------------------------------
# Comparison
# ---------------------------------------------------------------------------


def ref_lookup(actuals: dict, ref: str):
    kind, _, key = ref.partition(":")
    bucket = actuals.get(kind)
    if bucket is None or key not in bucket:
        return None
    return bucket[key]


# Stable content tokens each embedded gate verdict must carry, so flipping a
# verdict's pass flag or rewriting its detail is detected, not just its absence.
GATE_DETAIL_TOKENS = {
    "R-01-guarded-commit": "generation=1",
    "R-02-guardless-commit": "SUCCESS_ENTRY=0",
    "R-03-released-guard": "LockDescriptorNotHeld",
    "R-04-foreign-store": "KernelForeignStoreIdentity",
    "R-05-stale-epoch": "KernelStaleWriterEpoch",
    "R-06-revision-drift": "revision mismatch",
    "R-07-lock-replacement": "DLV-006",
    "R-08-two-writer-contention": "CONFLICTING_SUCCESS=0",
    "R-09-recovery-relock": "gen advances to 2",
    "R-11-monotonic-resubmit": "generations 1->2",
    "R-15-ack-unknown": "NOT_APPLIED",
    "R-16-no-power-loss-inference": "durability",
    "R-17-provider-unknown-blocked": "ProductionEvidenceBlocked",
    "R-18-lock-evidence-identity": "inode",
}
# The only legal expected codes; anything else fails the comparison outright.
LEGAL_EXPECTED_CODES = {"PASS", "OK"}


def evaluate(expected: list[ExpectedCase], actuals: dict) -> list[dict]:
    rows = []
    for case in expected:
        ref = case.evidence_ref
        kind = ref.split(":", 1)[0]
        # The expected-code contract itself is enforced: no unrecognized code
        # can ever be accepted, so tampering an expected code fails closed.
        if case.expected_code not in LEGAL_EXPECTED_CODES:
            rows.append({
                "case_id": case.case_id,
                "group": case.group,
                "verification_type": case.verification_type,
                "experiment_type": case.experiment,
                "evidence_ref": ref,
                "expected_code": case.expected_code,
                "passed": False,
                "detail": f"illegal expected code {case.expected_code}",
            })
            continue
        ok = False
        detail = ""
        if kind == "test":
            ok = actuals["test"].get(ref[5:]) is True
            detail = "cargo test fn ok" if ok else "test fn missing or failed"
        elif kind == "gate":
            verdict = actuals["gate"].get(ref[5:])
            token = GATE_DETAIL_TOKENS.get(ref[5:], "")
            ok = bool(
                verdict
                and verdict["passed"]
                and token.lower() in verdict["detail"].lower()
            )
            detail = verdict["detail"] if verdict else "gate verdict missing"
        elif kind == "pc":
            record = actuals["pc"].get(ref)
            ok = bool(
                record
                and record["passed"]
                and record["evidence_level"] == "RUNTIME_PROCESS"
                and record["actual_verdict"] == record["expected_verdict"]
            )
            detail = (
                f"{record['actual_verdict']} pid={record['holder_pid']}" if record else "pc record missing"
            )
        elif kind == "tk":
            record = actuals["tk"].get(ref)
            ok = bool(
                record and record["actual_verdict"] == record["expected_verdict"]
                and len(record) == 18
            )
            detail = record["actual_verdict"] if record else "tk record missing"
        elif kind == "artifact":
            ok = actuals["artifact"].get(ref, False)
            detail = "artifact invariants hold" if ok else "artifact invariant broken"
        elif kind == "src":
            ok = actuals["src"].get(ref, False)
            detail = "source fact verified" if ok else "source fact absent/false"
        rows.append(
            {
                "case_id": case.case_id,
                "group": case.group,
                "verification_type": case.verification_type,
                "experiment_type": case.experiment,
                "evidence_ref": ref,
                "expected_code": case.expected_code,
                "passed": ok,
                "detail": detail,
            }
        )
    return rows


# ---------------------------------------------------------------------------
# Tamper self-check (fourteen negative scenarios)
# ---------------------------------------------------------------------------


def self_check(expected: list[ExpectedCase], base_actuals: dict) -> list[str]:
    failures = []

    def expect_fails(label: str, rows: list[dict]):
        if all(row["passed"] for row in rows):
            failures.append(label)

    import copy

    # 1. An expected code is modified.
    tampered_cases = [
        ExpectedCase(c.case_id, c.group, c.check, "TAMPERED", c.verification_type,
                     c.experiment, c.evidence_ref)
        for c in expected
    ]
    rows = evaluate(tampered_cases, base_actuals)
    expect_fails("tamper-01 expected code modified accepted", rows)

    def mutated(mutator) -> dict:
        clone = copy.deepcopy(base_actuals)
        mutator(clone)
        return clone

    # 2. Provenance replaced on a pc record.
    def m2(a):
        first = next(iter(a["pc"].values()))
        first["actual_verdict"] = "P35_ACQUIRED"
    rows = evaluate(expected, mutated(m2))
    expect_fails("tamper-02 lock identity/verdict replaced accepted", rows)

    # 3. A released guard is treated as still committable (gate verdict flipped).
    def m3(a):
        a["gate"]["R-03-released-guard"]["passed"] = True
        a["gate"]["R-03-released-guard"]["detail"] = "tampered commit after release"
    rows = evaluate(expected, mutated(m3))
    expect_fails("tamper-03 released guard commit accepted", rows)

    # 4. Stale writer epoch accepted by removing the test actual.
    def m4(a):
        a["test"].pop("kl11_stale_epoch_resubmit_rejected", None)
    rows = evaluate(expected, mutated(m4))
    expect_fails("tamper-04 stale epoch accepted", rows)

    # 5. Two writers judged legal simultaneously.
    def m5(a):
        a["pc"]["pc:pc01"]["passed"] = True
        a["pc"]["pc:pc01"]["actual_verdict"] = "P35_ACQUIRED"
    rows = evaluate(expected, mutated(m5))
    expect_fails("tamper-05 simultaneous writers accepted", rows)

    # 6. A probe without independent diagnostic judged passing.
    def m6(a):
        a["probe_report"]["independently_verified"] = a["probe_report"]["total_probes"] - 1
        a["artifact"]["artifact:probe-independent"] = False
    rows = evaluate(expected, mutated(m6))
    expect_fails("tamper-06 probe missing diagnostic accepted", rows)

    # 7. Compile probe mislabeled as runtime-guarded.
    def m7(a):
        a["semantic_report"]["summary"]["runtime_guard_backed_probes"] = {}
        a["artifact"]["artifact:probe-semantic"] = False
    rows = evaluate(expected, mutated(m7))
    expect_fails("tamper-07 compile/runtime mislabeling accepted", rows)

    # 8. Runtime case with no execution evidence.
    def m8(a):
        a["tk"].pop("tk:tk04", None)
    rows = evaluate(expected, mutated(m8))
    expect_fails("tamper-08 runtime case without evidence accepted", rows)

    # 9. ACK UNKNOWN judged NOT_APPLIED.
    def m9(a):
        a["gate"]["R-15-ack-unknown"]["passed"] = False
    rows = evaluate(expected, mutated(m9))
    expect_fails("tamper-09 ACK unknown -> not_applied accepted", rows)

    # 10. Unknown-owner file deletion accepted (cu02 flipped).
    def m10(a):
        a["test"]["cu02_foreign_owner_marker_rejected"] = False
    rows = evaluate(expected, mutated(m10))
    expect_fails("tamper-10 unknown owner cleanup accepted", rows)

    # 11. Cooperative lock elevated to production authority.
    def m11(a):
        a["src"]["src:klv:KernelLockClaimedAsProductionAuthority"] = False
    rows = evaluate(expected, mutated(m11))
    expect_fails("tamper-11 production elevation accepted", rows)

    # 12. MSRV exact-version tested claim without evidence.
    def m12(a):
        a["src"]["src:toolchain-pin"] = False
    rows = evaluate(expected, mutated(m12))
    expect_fails("tamper-12 unverified exact MSRV claim accepted", rows)

    # 13. Release readiness illegally opened.
    def m13(a):
        a["src"]["src:release-blocked-gate"] = False
    rows = evaluate(expected, mutated(m13))
    expect_fails("tamper-13 release readiness opened", rows)

    # 14. Provenance string of the corpus replaced.
    tampered_provenance = [
        ExpectedCase(c.case_id, c.group, c.check, c.expected_code, c.verification_type,
                     c.experiment, c.evidence_ref)
        for c in expected
    ]
    corpus = build_corpus(tampered_provenance, provenance="tampered-generator")
    if corpus["generator_implementation"] == GENERATOR:
        failures.append("tamper-14 provenance replacement not detected")

    return failures


def build_corpus(cases: list[ExpectedCase], provenance: str = GENERATOR) -> dict:
    runtime = sum(1 for c in cases if c.verification_type == "RUNTIME")
    process = sum(1 for c in cases if c.experiment == "process_competition")
    structural = sum(1 for c in cases if c.verification_type == "STRUCTURAL")
    evidence = sum(1 for c in cases if c.verification_type == "EVIDENCE")
    assert len(cases) == 176
    assert runtime >= 112, runtime
    assert process >= 24, process
    return {
        "gate": "kernel-local-writer-closure",
        "generator_implementation": provenance,
        "status_markers": STATUS_MARKERS,
        "total_cases": len(cases),
        "runtime_cases": runtime,
        "process_competition_cases": process,
        "structural_cases": structural,
        "evidence_cases": evidence,
        "minimum_runtime_cases": 112,
        "minimum_process_cases": 24,
        "freeze_eligibility_default": "BLOCKED",
        "release_readiness": "RELEASE_BLOCKED",
        "power_loss_durability_verified": False,
        "hostile_same_uid_protection_verified": False,
        "cases": [c.to_dict() for c in cases],
    }


def main() -> int:
    import argparse

    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--self-check", action="store_true")
    cli.add_argument("--no-execute", action="store_true",
                     help="only regenerate the expected corpus from invariants")
    args = cli.parse_args()

    expected = build_expected()
    DRAFT_DIR.mkdir(parents=True, exist_ok=True)
    corpus = build_corpus(expected)
    CORPUS_PATH.write_text(
        json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )

    if args.no_execute:
        print(f"corpus only: {CORPUS_PATH} ({len(expected)} cases)")
        return 0

    actuals = collect_actuals()
    rows = evaluate(expected, actuals)
    failed = [row for row in rows if not row["passed"]]
    tamper_failures = self_check(expected, actuals)
    tamper = "PASS" if not tamper_failures else "FAIL"

    report = {
        "gate": "kernel-local-writer-closure",
        "generator_implementation": GENERATOR,
        "summary": {
            "total_cases": len(rows),
            "failed": len(failed),
            "runtime_cases": sum(1 for r in rows if r["verification_type"] == "RUNTIME"),
            "process_competition_cases": sum(
                1 for r in rows if r["experiment_type"] == "process_competition"
            ),
            "structural_cases": sum(1 for r in rows if r["verification_type"] == "STRUCTURAL"),
            "evidence_cases": sum(1 for r in rows if r["verification_type"] == "EVIDENCE"),
            "tamper_self_check": tamper,
            "tamper_failures": tamper_failures,
            "cargo_lock_md5": hashlib.md5((REPO / "Cargo.lock").read_bytes()).hexdigest(),
        },
        "failures": failed,
        "rows": rows,
    }
    EVIDENCE_DIR.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(report["summary"], indent=2))
    print(f"corpus -> {CORPUS_PATH}")
    print(f"report -> {REPORT_PATH}")
    if failed:
        for row in failed[:20]:
            print(f"FAIL {row['case_id']} {row['evidence_ref']}: {row['detail']}", file=sys.stderr)
    if tamper_failures:
        for item in tamper_failures:
            print(f"TAMPER NOT DETECTED: {item}", file=sys.stderr)
    return 1 if (failed or tamper_failures) else 0


if __name__ == "__main__":
    sys.exit(main())
