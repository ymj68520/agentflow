#!/usr/bin/env python3
"""P49 Gate P49-B0 record generator (AF-PHASE-P49-AUTHORIZED-CROSS-UID-
EXPERIMENT@1, section 2).

Emits ``p49-b0-gate-record.v1.json`` from the read-only host evidence in
the A0 input freeze. The gate is conjunctive: eight authorization elements
and four operational permission bits must all pass before P49-B1. In the
current environment every element is MISSING and every bit is
NOT_AUTHORIZED/FORBIDDEN, so the fixed disposition is P49_NOT_AUTHORIZED
with STOP. This tool cannot invent a VM, snapshot, UID, signature or time
window, and writes nothing outside the P49 evidence directory.

Stdlib only; run with ``python3 -I``.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from datetime import datetime, timezone

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FREEZE_REL = ("docs/implementation/evidence/p49-logs/p49-input-freeze.v1.json")
OUTPUT_REL = ("docs/implementation/evidence/p49-logs/p49-b0-gate-record.v1.json")

ELEMENTS = [
    (1, "vm_identity",
     "VM ID, image name plus image SHA-256, purpose, management platform/operator",
     "no VM identifier, image reference or hypervisor allocation exists; "
     "qemu-img/virsh/vboxmanage absent on the host"),
    (2, "host_network_isolation",
     "host isolation measures, VM egress scope, forbidden production targets",
     "no isolation contract; unprivileged development host, CapEff=0, "
     "AppArmor unconfined; no egress allow-list"),
    (3, "snapshot_rollback",
     "initial snapshot id/digest, rollback procedure, recovery acceptance owner",
     "no snapshot point or tested rollback procedure exists"),
    (4, "test_identities",
     "Service/Attacker/Admin UID/GID, all supplementary groups, creation authority",
     "only uid/gid 1000 exists; no second/third UID; useradd requires "
     "privilege without a grant"),
    (5, "mutable_scope",
     "VM-internal writable paths, mounts, modes/ACLs, change name-list, forbidden paths",
     "no allow-list issued; /tmp is root-owned 1777 on the same ext4 fs and "
     "cannot host a protected service tree"),
    (6, "responsible_owner",
     "person empowered to approve/stop with verifiable approval record",
     "no named owner in any packet"),
    (7, "utc_window",
     "ISO 8601 UTC start/end covering all windows and rollback",
     "no start/end bounds; no timestamp fabricated"),
    (8, "audit_preservation",
     "VM audit directory, read-only off-host preservation, preservation owner",
     "no audit directory or off-host read-only location designated"),
]

PERMISSION_BITS = [
    ("vm_provisioning", "NOT_AUTHORIZED", "requires elements 1-3"),
    ("guest_account_changes", "NOT_AUTHORIZED", "requires element 4 plus an "
     "administrative grant inside the VM"),
    ("guest_dac_acl_changes", "NOT_AUTHORIZED", "requires element 5"),
    ("cross_uid_process_execution", "NOT_AUTHORIZED", "requires elements 4-8 "
     "and a valid UTC window; real spawn only"),
    ("api_patch", "NOT_AUTHORIZED", "independent sub-charter; socket absent "
     "(API_NOT_IMPLEMENTED)"),
    ("mac_activation", "NOT_AUTHORIZED", "independent sub-charter; needs "
     "CAP_MAC_ADMIN"),
    ("destructive_tests", "NOT_AUTHORIZED", "independent sub-charter; "
     "CMV-056 stays BLOCKED"),
    ("host_production_dns_operations", "FORBIDDEN", "constant prohibition"),
    ("git_commit_push_merge_release", "FORBIDDEN", "constant prohibition; "
     "phase git operation count remains zero"),
]


def build() -> dict:
    freeze = json.load(open(os.path.join(REPO_ROOT, FREEZE_REL), encoding="utf-8"))
    host = freeze["host"]
    return {
        "schema": "p49-b0-gate-record-v1",
        "gate": "P49-B0",
        "generated_utc": datetime.now(timezone.utc)
        .strftime("%Y-%m-%dT%H:%M:%SZ"),
        "charter": "AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1",
        "authorization_scope_evaluated": "P49-A preparation only; no signed "
                                         "eight-element packet exists",
        "host_evidence": {
            "uid": host["uid"],
            "cap_eff": host["cap_eff"],
            "apparmor_self_profile": host["apparmor_self_profile"],
            "lsm_stack": host["lsm_stack"],
            "tmp_mode": host["tmp_dir"]["mode_octal"],
            "freeze_reference": FREEZE_REL,
        },
        "eight_elements": [
            {
                "element_id": f"E{i:02d}",
                "name": name,
                "requirement": requirement,
                "status": "MISSING",
                "evidence_value": "MISSING",
                "source_evidence": evidence,
                "required_remedy": "owner supplies a signed packet value "
                                   "verifiable at Gate P49-B0",
            }
            for i, name, requirement, evidence in ELEMENTS
        ],
        "permission_bits": [
            {"bit": bit, "status": status, "basis": basis}
            for bit, status, basis in PERMISSION_BITS
        ],
        "signature_block": {
            "responsible_owner": "MISSING",
            "authorization_time_utc": "MISSING",
            "validity_window": "MISSING",
            "authorization_signature_sha256": None,
            "rollback_acceptance_owner": "MISSING",
            "audit_owner": "MISSING",
            "approved_operation_set": "MISSING",
        },
        "vm_located": False,
        "snapshot_id": None,
        "rollback_verified": False,
        "b1_entered": False,
        "stop_enforced": True,
        "disposition": "P49_NOT_AUTHORIZED",
        "release_readiness": "RELEASE_BLOCKED",
        "non_claims": {"CMV-054": "BLOCKED", "CMV-055": "BLOCKED",
                       "CMV-056": "BLOCKED"},
        "next_action_for_owner": "deliver the signed eight-element packet "
                                 "and the four explicit permission bits; "
                                 "until then P49-B stays closed",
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
    missing = sum(1 for e in payload["eight_elements"]
                  if e["status"] == "MISSING")
    print(f"p49-b0-gate-record: elements MISSING={missing}/8; disposition="
          f"{payload['disposition']}; STOP enforced, B1 entered=false")
    return 0


if __name__ == "__main__":
    sys.exit(main())
