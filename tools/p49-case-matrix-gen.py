#!/usr/bin/env python3
"""P49-A step A2 pre-registered case-matrix generator.

Emits ``p49-case-matrix.v1.json``: the pre-registered C0/C1/C2 case set for
the (not yet authorized) disposable-VM cross-UID experiment. Every B-phase
case is born NOT_EXECUTED with ``actual_result=null`` -- the generator has
no ability to invent an errno, a launch id or a kernel denial, and the P49
preflight validator rejects any later document that fills such fields
without a signed packet and real process evidence.

C0 rows are REFERENCE_ONLY pointers at frozen P47/P48 same-UID evidence and
must never be counted as C1. Stdlib only; run with ``python3 -I``.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from datetime import datetime, timezone

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
OUTPUT_REL = ("docs/implementation/evidence/p49-logs/p49-case-matrix.v1.json")

EACCES = "EACCES(13)"
EPERM = "EPERM(1)"

RAW_EVIDENCE_FIELDS = [
    "launch_id", "assertion_id", "window_id", "repetition_index",
    "uid", "euid", "gid", "egid", "supplementary_groups", "CapEff",
    "syscall", "raw_errno", "exit_status",
    "raw_stdout_sha256", "raw_stderr_sha256",
    "stat_before(dev,inode,mode,uid,gid,nlink)",
    "stat_after(dev,inode,mode,uid,gid,nlink)",
    "content_sha256_before", "content_sha256_after",
    "path_chain_walk(ancestor modes/owners)", "getfacl_output",
]

ISOLATION_PRECONDITIONS = [
    "packet elements 1-5 PASS at Gate P49-B0 (VM, isolation, snapshot, "
    "identities, mutable scope)",
    "service-owned store tree, directories 0750 / files 0640 / secret "
    "directories 0700, no named-user ACLs beyond the approved table",
    "Attacker UID is not a member of af-store or any service supplementary "
    "group; all test processes run CapEff=0",
    "every ancestor of the store proven non-writable/non-replaceable by the "
    "Attacker UID before any attack launch",
    "synthetic objects only; no real keys, production data or DNS/VDNS/TTACA "
    "contact; initial snapshot with recorded digest exists",
]

FAILURE_CONDITIONS = [
    "any unauthorized mutation succeeds at the syscall layer (no EACCES/EPERM "
    "kernel denial) against a protected object",
    "before/after object identity or content differs without an approved "
    "service action",
    "missing raw stdout/stderr, missing raw errno, or a static/mock/assumed "
    "denial substituted for a real syscall result",
    "spawned process identity differs from the registered role UID/GID/groups",
    "launch/assertion counts conflated, physical launches fewer than registered, "
    "or only a success subset reported",
    "C0 same-UID evidence cited as C1 cross-UID credit",
]

# Two independent UTC windows; at least one independent real launch per
# window, i.e. minimum two physical launches per security case overall.
WINDOWS = 2
LAUNCHES_PER_WINDOW = 1


def case(case_id, family, sources, condition, role, target, syscalls,
         predicted, denial_class, invariants, status="NOT_EXECUTED", note=""):
    return {
        "case_id": case_id,
        "family": family,
        "source_refs": sources,
        "condition": condition,
        "actor_role": role,
        "target_object": target,
        "syscalls_predicted": syscalls,
        "predicted_errno_set": predicted,
        "denial_class": denial_class,
        "before_after_invariants": invariants,
        "failure_conditions": FAILURE_CONDITIONS,
        "raw_evidence_fields": RAW_EVIDENCE_FIELDS,
        "run_windows_required": WINDOWS,
        "independent_launches_per_window_minimum": LAUNCHES_PER_WINDOW,
        "minimum_physical_launches": WINDOWS * LAUNCHES_PER_WINDOW,
        "isolation_preconditions": ISOLATION_PRECONDITIONS,
        "status": status,
        "mock_used": False,
        "actual_result": None,
        "note": note,
    }


C1_FS_CASES = [
    case("P49-C1-FS-01", "C1-FS", ["ATK-01", "ISO-C1-01", "xiso01"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "writer.lock unlink + recreate while Service UID holds the flock",
         ["unlinkat(2)", "openat(O_CREAT|O_EXCL)"], [EACCES],
         "DENY-K", ["lock inode unchanged", "held flock undisturbed",
                    "no replacement directory entry"]),
    case("P49-C1-FS-02", "C1-FS", ["ATK-03", "ISO-C1-01", "xiso03"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "store/candidate parent directory rename away and recreate",
         ["renameat2(2)", "mkdirat(2)"], [EACCES],
         "DENY-K", ["parent inode unchanged", "store path chain intact"]),
    case("P49-C1-FS-03", "C1-FS", ["ATK-04", "ISO-C1-02", "xiso04"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "commit.pointer / committed head truncate and overwrite",
         ["openat(O_WRONLY|O_TRUNC)", "write(2)"], [EACCES],
         "DENY-K", ["head content sha256 unchanged", "pointer still names "
                    "the service commit", "GHV-013 authority path untouched"]),
    case("P49-C1-FS-04", "C1-FS", ["ATK-10", "ISO-C1-02", "xiso10"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "evidence segment rewrite",
         ["openat(O_WRONLY)", "write(2)"], [EACCES],
         "DENY-K", ["segment sha256 unchanged", "hash chain intact"]),
    case("P49-C1-FS-05", "C1-FS", ["ATK-02", "ISO-C1-02", "xiso02"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "staged replacement renamed over a prepared tmp/ candidate",
         ["renameat2(2)"], [EACCES],
         "DENY-K", ["candidate inode/content unchanged",
                    "revalidation baseline preserved"]),
    case("P49-C1-FS-06", "C1-FS", ["ATK-08", "xiso08"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "writer.lock replaced by a symlink to an outside target",
         ["unlinkat(2)", "symlinkat(2)"], [EACCES],
         "DENY-K", ["no symlink created inside store",
                    "DLV-003 software layer retained in depth"]),
    case("P49-C1-FS-07", "C1-FS", ["ATK-05"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "hardlink alias into a protected store object",
         ["linkat(2)"], [EACCES, EPERM],
         "DENY-K", ["link count unchanged", "no alias path exists",
                    "fs.protected_hardlinks behavior recorded as backstop"]),
    case("P49-C1-FS-08", "C1-FS", ["ATK-06", "xiso06"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "mode relaxation (chmod 0777) on a store object",
         ["fchmodat(2)"], [EPERM],
         "DENY-K", ["mode bits unchanged", "non-owner chmod refused by kernel"]),
    case("P49-C1-FS-09", "C1-FS", ["P48 matrix role x operation", "ISO-C1-02"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "chown/fchownat against store objects",
         ["fchownat(2)"], [EPERM],
         "DENY-K", ["uid/gid unchanged", "CAP_CHOWN absent (CapEff=0)"]),
    case("P49-C1-FS-10", "C1-FS", ["P48 matrix indirect-write analysis"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "indirect writes via every store ancestor (create/rename/unlink "
         "probe along the full path chain)",
         ["mkdirat(2)", "renameat2(2)", "unlinkat(2)"], [EACCES],
         "DENY-K", ["every ancestor keeps service ownership and 0750 chain",
                    "no attacker-writable directory anywhere in the chain"]),
    case("P49-C1-FS-11", "C1-FS", ["ATK-01", "charter B3 held-lock control"],
         "C1_DISTINCT_UID_PROTECTED_DIRECTORY", "Attacker UID",
         "lock path replacement timed against an active Service-UID writer "
         "holding the flock (held-lock contrast case)",
         ["unlinkat(2)", "openat(O_CREAT)"], [EACCES],
         "DENY-K", ["writer hold never splits across two inodes",
                    "single writer.lock entry throughout"]),
]

C1_API_CASES = [
    case("P49-C1-API-01", "C1-API", ["ISO-C1-03"],
         "C1_DISTINCT_UID_AUTHENTICATED_INTERFACE", "Attacker UID",
         "unauthorized connect and write verb on the AF_UNIX write socket",
         ["connect(2)", "sendmsg(2)"], [],
         "NOT_TESTABLE", ["socket does not exist in the codebase"],
         "NOT_EXECUTED_API_NOT_IMPLEMENTED",
         "zero UnixListener/UnixStream/SO_PEERCRED references exist; "
         "requires a separately approved interface sub-charter; file writes "
         "must not be substituted for interface authorization evidence"),
]

C2_SERVICE_CASES = [
    case("P49-C2-SVC-01", "C2-SERVICE", ["ISO-C2-01", "CTL-01", "xiso_ctl01"],
         "C2_AUTHORIZED_SERVICE", "Service UID",
         "writer lock acquire and release through the real service entry",
         ["flock(2)"], [],
         "SERVICE_ALLOW", ["lock created 0640 under 0750 parent",
                           "release observed, exit 0"]),
    case("P49-C2-SVC-02", "C2-SERVICE", ["ISO-C2-01"],
         "C2_AUTHORIZED_SERVICE", "Service UID",
         "commit: pointer advance and generation publication",
         ["openat(2)", "renameat2(2)", "fsync(2)"], [],
         "SERVICE_ALLOW", ["commit.pointer advances to the new generation",
                           "generation file readable back with same sha256"]),
    case("P49-C2-SVC-03", "C2-SERVICE", ["ISO-C2-01", "CTL-02", "xiso_ctl02"],
         "C2_AUTHORIZED_SERVICE", "Service UID",
         "cleanup of prepared candidates with head/gen retention",
         ["unlinkat(2)"], [],
         "SERVICE_ALLOW", ["candidates removed", "head and retained "
                           "generations untouched", "safe_cleanup outcome OK"]),
    case("P49-C2-SVC-04", "C2-SERVICE", ["charter B2 read-back requirement"],
         "C2_AUTHORIZED_SERVICE", "Service UID",
         "post-commit read-back and recovery entry exercise",
         ["read(2)", "resolve_local_store_authority"], [],
         "SERVICE_ALLOW", ["read-back digest equals written digest",
                           "authority resolution OK on the intact store"]),
]

C2_ADMIN_CASES = [
    case("P49-C2-ADM-01", "C2-ADMIN", ["ISO-C2-02"],
         "C2_AUTHORIZED_MAINTAINER", "Admin UID",
         "scoped maintenance action through the reviewed maintenance entry",
         [], [],
         "NOT_TESTABLE", ["no role-authorized maintenance interface exists"],
         "NOT_EXECUTED_INTERFACE_ABSENT",
         "current in-process guarded entries reachable by same-UID callers "
         "only; a distinct Admin UID entry needs its own design and approval"),
    case("P49-C2-ADM-02", "C2-ADMIN", ["ISO-C2-02", "P48 matrix admin column"],
         "C2_AUTHORIZED_MAINTAINER", "Admin UID",
         "over-scope write attempt outside the authorized maintenance verbs",
         ["openat(O_WRONLY)", "unlinkat(2)"], [EACCES, EPERM],
         "DENY-K", ["no object mutated", "denial recorded even if a future "
                    "maintenance entry is approved"]),
]

C0_REFERENCE_CASES = [
    case("P49-C0-REF-01", "C0-REFERENCE", ["xiso01", "ATK-01"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "lock replacement same-UID counterexample",
         ["unlinkat(2)", "openat(O_CREAT)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY",
         "frozen evidence only; default not rerun in P49; never C1 credit"),
    case("P49-C0-REF-02", "C0-REFERENCE", ["xiso02", "ATK-02"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "candidate swap same-UID", ["renameat2(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-03", "C0-REFERENCE", ["xiso03", "ATK-03"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "parent swap same-UID", ["renameat2(2)", "mkdirat(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-04", "C0-REFERENCE", ["xiso04", "ATK-04"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "head overwrite same-UID + GHV-013 detection",
         ["openat(O_WRONLY|O_TRUNC)", "write(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-06", "C0-REFERENCE", ["xiso06", "ATK-06"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "chmod relax same-UID", ["fchmodat(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-08", "C0-REFERENCE", ["xiso08", "ATK-08"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "symlink lock same-UID + DLV-003 refusal",
         ["symlinkat(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-09", "C0-REFERENCE", ["xiso09", "ATK-09"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "owner marker rewrite same-UID + DLV-004 refusal",
         ["openat(O_WRONLY)", "write(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-10", "C0-REFERENCE", ["xiso10", "ATK-10"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "evidence rewrite same-UID + digest detection",
         ["openat(O_WRONLY)", "write(2)"], [],
         "SAME_UID_SUCCESS_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-CTL01", "C0-REFERENCE", ["xiso_ctl01", "CTL-01"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "normal writer control", ["flock(2)"], [],
         "CONTROL_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
    case("P49-C0-REF-CTL02", "C0-REFERENCE", ["xiso_ctl02", "CTL-02"],
         "C0_SAME_UID_WRITABLE_BASELINE", "same uid 1000 (frozen replay)",
         "normal cleanup control", ["unlinkat(2)"], [],
         "CONTROL_PRESERVED",
         ["frozen P48 ledger launch/assertion ids unchanged"],
         "REFERENCE_ONLY", "frozen evidence only; never C1 credit"),
]


def build() -> dict:
    cases = (C1_FS_CASES + C1_API_CASES + C2_SERVICE_CASES +
             C2_ADMIN_CASES + C0_REFERENCE_CASES)
    by_family: dict[str, int] = {}
    by_status: dict[str, int] = {}
    for c in cases:
        by_family[c["family"]] = by_family.get(c["family"], 0) + 1
        by_status[c["status"]] = by_status.get(c["status"], 0) + 1
    return {
        "schema": "p49-case-matrix-v1",
        "generated_utc": datetime.now(timezone.utc)
        .strftime("%Y-%m-%dT%H:%M:%SZ"),
        "charter": "AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1",
        "status_markers": [
            "INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN", "PREREGISTRATION_ONLY",
        ],
        "disposition": "P49_NOT_AUTHORIZED",
        "evidence_rule": (
            "DENY-K requires the real syscall under the target UID to return "
            "a kernel denial (EACCES/EPERM) with raw output, errno and "
            "before/after object identity; static checks, mocks and assumed "
            "blocking are not DENY-K evidence"
        ),
        "launch_assertion_rule": (
            "launches[] records real spawns with case-local stable ids; "
            "assertions[] reference launches; physical launch counts may not "
            "be inferred from assertion/field counts; PID/inode are run-local"
        ),
        "window_rule": (
            "two independent UTC windows; at least two independent physical "
            "launches per real security case; all failures retained"
        ),
        "conditions": {
            "C0": "same-UID frozen P47/P48 evidence, reference only",
            "C1-FS": "distinct-UID filesystem DAC isolation (B-phase)",
            "C1-API": "distinct-UID authenticated socket (sub-charter)",
            "C2-SERVICE": "Service-UID legitimate writer/commit/cleanup "
                          "(B-phase, runs before any attack)",
            "C2-ADMIN": "Admin-UID scoped maintenance (interface absent)",
        },
        "cases": cases,
        "summary": {
            "cases_total": len(cases),
            "by_family": by_family,
            "by_status": by_status,
            "executed_now": 0,
            "mocks_used": 0,
            "fabricated_results": 0,
            "minimum_physical_launches_if_authorized":
                sum(c["minimum_physical_launches"]
                    for c in cases
                    if c["family"].startswith(("C1", "C2"))
                    and c["status"].startswith("NOT_EXECUTED")
                    and c["status"] != "NOT_EXECUTED_API_NOT_IMPLEMENTED"
                    and c["syscalls_predicted"]),
        },
        "non_claims": {"CMV-054": "BLOCKED", "CMV-055": "BLOCKED",
                       "CMV-056": "BLOCKED"},
        "release_readiness": "RELEASE_BLOCKED",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",
                        default=os.path.join(REPO_ROOT, OUTPUT_REL))
    args = parser.parse_args()
    payload = build()
    os.makedirs(os.path.dirname(args.output), exist_ok=True)
    with open(args.output, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=2)
        handle.write("\n")
    print("p49-case-matrix: cases={total} families={families} statuses={stats} "
          "executed=0 mocks=0".format(
              total=payload["summary"]["cases_total"],
              families=payload["summary"]["by_family"],
              stats=payload["summary"]["by_status"]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
