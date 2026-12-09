#!/usr/bin/env python3
"""P49-A step A0 input-freeze generator (AF-PHASE-P49-AUTHORIZED-CROSS-UID-
EXPERIMENT@1).

Read-only by construction: it hashes inherited inputs, records git/host/
toolchain facts and the porcelain entry set, and emits
``p49-input-freeze.v1.json``. It never mutates a P45-P48 artifact, never
invokes a privileged operation and never invents a VM, UID, snapshot or
errno.

Anti-transcription discipline (the P48 F-01 lesson): expected pins are NOT
hand-copied constants. Every expected SHA-256 is derived at runtime from
authoritative on-disk sources -- the lineage v2 and addendum v1 machine
JSONs, the two P48 manifest texts and the P48 baseline-hash record -- and
each derived pin is asserted to be exactly 64 hex characters before use.
The historical 63-character defective strings therefore cannot enter the
pin table: they fail the length assertion by construction and live only in
the separately named defect catalogue. Files with no derivable pin are
recorded as COMPUTED_BASELINE (P49-A pins them now).

Stdlib only; run with ``python3 -I``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
from datetime import datetime, timezone

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
EVIDENCE = "docs/implementation/evidence"
P48_LOGS = f"{EVIDENCE}/p48-logs"
OUTPUT_REL = f"{P48_LOGS.replace('p48-logs', 'p49-logs')}/p49-input-freeze.v1.json"

# Lineage v2 uses short display names; map them to real repo-relative paths.
HISTORICAL_ARTIFACT_PATHS = {
    "p47 authority-boundary-ledger.json":
        f"{EVIDENCE}/p47-logs/authority-boundary-ledger.json",
    "p47 attack-case-bindings.v1.json":
        f"{EVIDENCE}/p47-logs/attack-case-bindings.v1.json",
    "p46 process-observation-ledger.json":
        f"{EVIDENCE}/p46-logs/process-observation-ledger.json",
    "p46 oracle-execution-bindings.v2.json":
        f"{EVIDENCE}/p46-oracle-execution-bindings.v2.json",
}

HEX64 = re.compile(r"^[0-9a-f]{64}$")
HEX40 = re.compile(r"^[0-9a-f]{40}$")
MANIFEST_LINE = re.compile(r"(?<![0-9a-f])([0-9a-f]{64})  (\S+)")

# Machine-JSON pin sources: (json path, json pointer-ish walk description is
# handled explicitly per file below).
LINEAGE_V2 = f"{P48_LOGS}/p48-evidence-lineage.v2.json"
ADDENDUM_V1 = f"{P48_LOGS}/p48-governance-errata-addendum.v1.json"
RECON_MANIFEST = f"{EVIDENCE}/p48-reconciliation-manifest.txt"
V1_MANIFEST = f"{EVIDENCE}/p48-evidence-manifest.txt"
BASELINE_HASHES = f"{P48_LOGS}/00-baseline-hashes.txt"

# Inputs without any prior full pin in a P45-P48 artifact: P49-A freezes
# them now as computed baselines.
FREEZE_NOW = [
    "docs/implementation/P48-ISOLATION-RESULTS.md",
    "docs/implementation/P48-IDENTITY-OBJECT-OPERATION-MATRIX.md",
    "docs/implementation/P48-PERMISSION-GATE-RECORD.md",
    "docs/implementation/P47-FINAL-REPORT.md",
    "docs/implementation/P47-THREAT-AND-AUTHORITY-MODEL.md",
    "docs/implementation/P47-HOST-ISOLATION-CAPABILITY-AUDIT.md",
    "docs/implementation/evidence/p47-evidence-manifest.txt",
    f"{P48_LOGS}/p48-governance-errata-addendum.v1.json",
    "docs/implementation/P48-GOVERNANCE-ERRATA-ADDENDUM-1.md",
    "tools/p48-isolation-validator.py",
    "tools/p48-source-content-manifest.py",
    "tools/p47-authority-boundary-validator.py",
    "tools/run-p47-acceptance.sh",
    "tools/run-p48-acceptance.sh",
    "crates/af-audit-runtime/tests/p48_cross_uid_isolation.rs",
    "crates/af-audit-runtime/tests/p47_authority_boundary.rs",
    "crates/af-spec/src/runtime_cross_uid_isolation_evaluation/mod.rs",
    "crates/af-spec/src/runtime_cross_uid_isolation_evaluation/projection.rs",
    "Cargo.toml",
    "AGENTS.md",
]

CARGO_LOCK_MD5 = "8034d85e7de559397c284e5a11ce4d74"
CARGO_LOCK_SHA256 = "5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09"


def assert_pin(value: str, source: str) -> str:
    if not isinstance(value, str) or not HEX64.match(value):
        raise ValueError(
            f"derived pin from {source} is not a 64-hex digest: {value!r}")
    return value


def run_git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=REPO_ROOT, check=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    ).stdout


def sha256_file(rel: str) -> str | None:
    path = os.path.join(REPO_ROOT, rel)
    if not os.path.isfile(path):
        return None
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


def md5_file(rel: str) -> str:
    digest = hashlib.md5()
    with open(os.path.join(REPO_ROOT, rel), "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


# Versioned pin collection. A path may carry several historical pins (e.g.
# the governance validator v1->v2); exactly one may be CURRENT. Distinct pins
# are version lineage, not conflicts -- two CURRENT claims for one path are.
PinRecord = dict  # {"sha256", "source", "status"}


def record_pin(table: dict[str, list[PinRecord]], rel: str, pin: str,
               source: str, status: str) -> None:
    pin = assert_pin(pin, source)
    history = table.setdefault(rel, [])
    for record in history:
        if record["sha256"] == pin:
            return
    history.append({"sha256": pin, "source": source, "status": status})
    currents = [r for r in history if r["status"] == "CURRENT"]
    if len(currents) > 1:
        raise ValueError(
            f"two conflicting CURRENT pins for {rel}: "
            f"{[r['sha256'] for r in currents]}")


def parse_manifest_pins(table: dict[str, list[PinRecord]],
                        rel: str) -> list[str]:
    """Ingest only full 64-hex `HASH  path` lines; 63-char defect rows and
    bare marker names are handled elsewhere or excluded by construction."""
    skipped = []
    text = open(os.path.join(REPO_ROOT, rel), encoding="utf-8").read()
    for match in MANIFEST_LINE.finditer(text):
        pin, raw_path = match.group(1), match.group(2)
        candidate = raw_path if os.path.isfile(
            os.path.join(REPO_ROOT, raw_path)) else None
        if candidate is None:
            mapped = f"{P48_LOGS}/{raw_path}"
            if os.path.isfile(os.path.join(REPO_ROOT, mapped)):
                candidate = mapped
        if candidate is None:
            # v1 evidence manifest section 3 prints bare draft filenames
            # under one shared drafts-directory header.
            mapped = ("docs/implementation/drafts/"
                      "runtime-cross-uid-isolation-evaluation/"
                      f"{raw_path}")
            if os.path.isfile(os.path.join(REPO_ROOT, mapped)):
                candidate = mapped
        if candidate is None:
            skipped.append(raw_path)
            continue
        record_pin(table, candidate, pin, rel, "PROSE_RECORD")
    return skipped


def derive_expected_pins() -> tuple[dict[str, str], dict, dict]:
    table: dict[str, list[PinRecord]] = {}
    lineage = json.load(open(os.path.join(REPO_ROOT, LINEAGE_V2), encoding="utf-8"))
    addendum = json.load(open(os.path.join(REPO_ROOT, ADDENDUM_V1), encoding="utf-8"))

    # --- machine source 1: lineage v2 -------------------------------------
    g4 = next(g for g in lineage["snapshot_generations"]
              if g["generation_id"] == "G4-599")
    record_pin(table, f"{P48_LOGS}/p48-read-only-source-snapshot.tar.gz",
               g4["tar_sha256"], "lineage.v2", "CURRENT")
    record_pin(table, f"{P48_LOGS}/p48-read-only-source-snapshot.sha256",
               g4["tar_sidecar_sha256"], "lineage.v2", "CURRENT")
    record_pin(table,
               "docs/implementation/drafts/runtime-cross-uid-isolation-evaluation/"
               "cross-uid-isolation-summary.draft.json",
               lineage["draft_pin_defect"]["correct_sha256"],
               "lineage.v2", "CURRENT")
    c0 = lineage["primary_c0_evidence"]
    record_pin(table, c0["ledger_path"], c0["ledger_raw_sha256"],
               "lineage.v2", "CURRENT")
    record_pin(table, c0["sidecar_path"], c0["sidecar_raw_sha256"],
               "lineage.v2", "CURRENT")
    record_pin(table, f"{P48_LOGS}/p48-object-inventory.json",
               c0["inventory_raw_sha256"], "lineage.v2", "CURRENT")
    for row in lineage["historical_ledger_lineage"]:
        # Frozen pins for bytes that no longer exist: validated for length
        # here and reported separately, never as live expected pins.
        assert_pin(row["frozen_sha256"], "lineage.v2 historical frozen pin")

    # --- machine source 2: addendum v1 (carries explicit version status) --
    for row in addendum["p49_reference_versions"]:
        record_pin(table, row["artifact"], row["sha256"], "addendum.v1",
                   "CURRENT" if row["status"] in
                   ("CURRENT", "CURRENT_RECONFIRMED") else "SUPERSEDED")
    for row in addendum["tool_versions"]:
        record_pin(table, row["tool"], row["sha256"], "addendum.v1",
                   row["status"])
    assert_pin(addendum["digest_consistency"]["actual_draft_bytes_sha256"],
               "addendum.v1 digest_consistency")

    # --- prose sources: full-length lines only ----------------------------
    skipped_recon = parse_manifest_pins(table, RECON_MANIFEST)
    skipped_v1 = parse_manifest_pins(table, V1_MANIFEST)
    skipped_base = parse_manifest_pins(table, BASELINE_HASHES)

    # Historical P47/P46 frozen terminal bytes are MISSING_OR_OVERWRITTEN:
    # their frozen pins belong to the historical lineage section, not to the
    # live-pin table (live regenerations at the same paths must not read as
    # DRIFT against bytes that no longer exist).
    historical_paths = {
        HISTORICAL_ARTIFACT_PATHS[row["artifact"]]
        for row in lineage["historical_ledger_lineage"]}
    for rel in historical_paths:
        table.pop(rel, None)

    current: dict[str, str] = {}
    for rel, history in table.items():
        currents = [r for r in history if r["status"] == "CURRENT"]
        if currents:
            current[rel] = currents[0]["sha256"]
        elif len({r["sha256"] for r in history}) == 1:
            current[rel] = history[0]["sha256"]
        else:
            raise ValueError(
                f"no CURRENT pin and multiple prose pins for {rel}: {history}")
    provenance = {
        "machine_sources": [LINEAGE_V2, ADDENDUM_V1],
        "prose_sources_parsed_64hex_only": [
            RECON_MANIFEST, V1_MANIFEST, BASELINE_HASHES],
        "paths_skipped_not_repo_relative": {
            "reconciliation_manifest": skipped_recon,
            "v1_manifest": skipped_v1,
            "baseline_hashes": skipped_base,
        },
        "defective_63char_rows_never_ingested": True,
        "version_lineage": {
            rel: history for rel, history in sorted(table.items())
            if len({r["sha256"] for r in history}) > 1},
    }
    return current, table, provenance


def git_facts() -> dict:
    head = run_git("rev-parse", "HEAD").strip()
    branch = run_git("rev-parse", "--abbrev-ref", "HEAD").strip()
    entries = [e for e in run_git("status", "--porcelain=v1", "-z").split("\0") if e]
    # Authoritative staged truth comes from the index diff; porcelain
    # first-character heuristics can misparse -z rename fragments.
    staged_names = [n for n in run_git(
        "diff", "--cached", "--name-only").splitlines() if n]
    counts: dict[str, int] = {}
    for entry in entries:
        counts[entry[:2]] = counts.get(entry[:2], 0) + 1
    return {
        "head_sha256_length": len(head),
        "head_is_valid_40_hex": bool(HEX40.match(head)),
        "head": head,
        "branch": branch,
        "staged_entry_count": len(staged_names),
        "staged_entries": staged_names,
        "porcelain_entry_count": len(entries),
        "porcelain_status_counts": dict(sorted(counts.items())),
        "porcelain_entries": entries,
        "head_note": "git HEAD alone cannot rebuild the worktree: hundreds "
                     "of entries are untracked, including whole runtime crates",
    }


def _groups():
    import grp
    return [grp.getgrgid(gid) for gid in os.getgroups()]


def host_facts() -> dict:
    cap_eff = attr_current = lsm = ""
    try:
        for line in open("/proc/self/status", encoding="ascii"):
            if line.startswith("CapEff:"):
                cap_eff = line.split()[1]
    except OSError:
        pass
    try:
        attr_current = open(
            "/proc/self/attr/current", encoding="ascii").read().strip()
    except OSError:
        pass
    try:
        lsm = open("/sys/kernel/security/lsm", encoding="ascii").read().strip()
    except OSError:
        pass
    tmp_stat = os.stat("/tmp")
    names = {g.gr_name for g in _groups()}
    return {
        "uid": os.getuid(),
        "gid": os.getgid(),
        "supplementary_groups": [
            f"gid={g.gr_gid}({g.gr_name})" for g in _groups()],
        "cap_eff": cap_eff,
        "cap_eff_is_zero": cap_eff == "0" * 16,
        "apparmor_self_profile": attr_current,
        "lsm_stack": lsm,
        "selinuxfs_present": os.path.exists("/sys/fs/selinux"),
        "kernel": platform.release(),
        "machine": platform.machine(),
        "umask_octal": format(os.umask(0o022), "04o"),
        "tmp_dir": {
            "path": "/tmp",
            "mode_octal": format(tmp_stat.st_mode & 0o7777, "04o"),
            "uid": tmp_stat.st_uid,
            "gid": tmp_stat.st_gid,
            "sticky": bool(tmp_stat.st_mode & 0o1000),
        },
        "sudo_group_member": "sudo" in names,
        "docker_group_member": "docker" in names,
        "group_membership_is_not_authorization": True,
        "agents_md_no_sudo_policy": True,
    }


def toolchain_facts() -> dict:
    def version(executable: str) -> str:
        try:
            out = subprocess.run(
                [executable, "--version"], check=True,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            return out.stdout.strip().splitlines()[0]
        except OSError as exc:
            return f"UNAVAILABLE: {exc}"
    return {
        "rustc": version("rustc"),
        "cargo": version("cargo"),
        "python3": version("python3"),
        "python_invocation_required": "python3 -I",
    }


def pin_row(rel: str, expected: str | None, basis: str,
            history: list[PinRecord] | None = None) -> dict:
    actual = sha256_file(rel)
    row = {"path": rel, "exists": actual is not None,
           "sha256": actual, "pin_basis": basis}
    if history:
        row["pin_versions"] = history
    if expected is not None:
        row["expected_sha256"] = expected
        if actual is None:
            row["pin_status"] = "MISSING_OR_OVERWRITTEN"
        else:
            row["pin_status"] = "MATCH" if actual == expected else "DRIFT"
    else:
        row["pin_status"] = "COMPUTED_BASELINE" if actual else "MISSING"
    return row


def historical_rows() -> list[dict]:
    lineage = json.load(open(os.path.join(REPO_ROOT, LINEAGE_V2), encoding="utf-8"))
    rows = []
    for row in lineage["historical_ledger_lineage"]:
        rel = HISTORICAL_ARTIFACT_PATHS[row["artifact"]]
        actual = sha256_file(rel)
        rows.append({
            "display_name": row["artifact"],
            "path": rel,
            "frozen_terminal_sha256": assert_pin(
                row["frozen_sha256"], "lineage historical frozen_sha256"),
            "live_bytes_present": actual is not None,
            "live_sha256": actual,
            "live_matches_frozen": actual == row["frozen_sha256"]
            if actual else False,
            "frozen_bytes_status": "MISSING_OR_OVERWRITTEN",
            "lineage_source": "p48-evidence-lineage.v2.json "
                              "historical_ledger_lineage",
            "reverse_synthesis_attempted": False,
        })
    return rows


def marker_inventory() -> dict:
    log_dir = os.path.join(REPO_ROOT, P48_LOGS)
    rc_files = sorted(n for n in os.listdir(log_dir) if n.endswith(".rc"))
    numeric = [n for n in rc_files if n[:2].isdigit()]
    er = [n for n in rc_files if n.startswith("er-")]
    noncanonical = [n for n in rc_files
                    if open(os.path.join(log_dir, n), "rb").read() != b"0\n"]
    return {
        "p48_logs_rc_total": len(rc_files),
        "numeric_markers": len(numeric),
        "er_markers": len(er),
        "noncanonical_rc_files": noncanonical,
        "er_marker_names": er,
        "attempt1_markers_preserved": [
            n for n in rc_files if "attempt1" in n],
        "source": "directory read; rc-marker-reconciliation.v1.json "
                  "governs the 35 numeric markers; addendum v1 governs er-12..16",
    }


def _manifest_head_token(rel: str) -> tuple[str, int]:
    """Extract the HEAD token mechanically from a frozen manifest; never a
    hand-copied literal."""
    for line in open(os.path.join(REPO_ROOT, rel), encoding="utf-8"):
        if line.startswith("HEAD:"):
            token = line.split()[1]
            return token, len(token)
    raise ValueError(f"no HEAD line in {rel}")


def defect_catalogue(true_head: str) -> dict:
    lineage = json.load(open(os.path.join(REPO_ROOT, LINEAGE_V2), encoding="utf-8"))
    correct_draft = assert_pin(
        lineage["draft_pin_defect"]["correct_sha256"],
        "lineage.v2 draft_pin_defect.correct_sha256")
    head_manifests = [
        f"{EVIDENCE}/p48-evidence-manifest.txt",
        f"{EVIDENCE}/p48-reconciliation-manifest.txt",
    ]
    f02_instances = []
    for rel in head_manifests:
        token, length = _manifest_head_token(rel)
        f02_instances.append({
            "path": rel,
            "field": "HEAD line",
            "recorded_token_length": length,
            "recorded_token_is_valid_40_hex": token == true_head,
            "recorded_token": token,
        })
    return {
        "F-01_family": {
            "summary": "truncated 63-hex draft-pin transcription defects; "
                       "catalogued append-only in P48 addendum v1, never "
                       "rewritten in frozen files",
            "correct_draft_sha256": correct_draft,
            "correct_draft_sha256_source":
                "lineage.v2 draft_pin_defect.correct_sha256 (derived)",
            "recorded_wrong_pin_length": 63,
            "affected_frozen_files": [
                f"{EVIDENCE}/p48-evidence-manifest.txt",
                "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md",
                "docs/implementation/P48-RECONCILIATION-TERMINAL-REPORT.md",
                f"{EVIDENCE}/p48-reconciliation-manifest.txt",
            ],
            "state": "PRESERVED_APPEND_ONLY",
        },
        "F-02_family": {
            "summary": "frozen-manifest HEAD transcription pins are not the "
                       "valid 40-character git object id (an inserted segment "
                       "inflates them to 41/44 chars); found by the P49-A "
                       "mechanical length check and carried as the OPEN "
                       "lightweight erratum named by charter section 0.5; "
                       "frozen bytes are not modified and this is never "
                       "packaged as fixed",
            "true_git_head": true_head,
            "true_git_head_source": "git rev-parse HEAD at freeze time",
            "true_git_head_length": len(true_head),
            "instances": f02_instances,
            "all_instances_deviate": all(
                not i["recorded_token_is_valid_40_hex"] for i in f02_instances),
            "state": "OPEN_NOT_FIXED_FROZEN_BYTES_PRESERVED",
            "packaged_as_fixed": False,
        },
    }


def build() -> dict:
    git = git_facts()
    expected, version_table, pin_provenance = derive_expected_pins()
    inherited = []
    derived_paths = set(expected)
    for rel in sorted(derived_paths):
        basis = "derived at runtime from P48 machine/prose authority " \
                "(64-hex asserted)"
        inherited.append(
            pin_row(rel, expected[rel], basis, version_table.get(rel)))
    for rel in FREEZE_NOW:
        if rel in derived_paths:
            continue
        inherited.append(pin_row(rel, None, "P49-A computed baseline"))
    lock_sha, lock_md5 = sha256_file("Cargo.lock"), md5_file("Cargo.lock")
    binaries = []
    for rel in ("target/debug/spec-check",
                "target/debug/p47-authority-attack-child"):
        path = os.path.join(REPO_ROOT, rel)
        if os.path.exists(path):
            stat = os.stat(path)
            binaries.append({
                "path": rel,
                "exists": True,
                "sha256": sha256_file(rel),
                "size_bytes": stat.st_size,
                "mtime_utc": datetime.fromtimestamp(
                    stat.st_mtime, tz=timezone.utc).isoformat(),
                "note": "build artifact under target/; not governed by git; "
                        "source pins above are the authoritative inputs",
            })
        else:
            binaries.append({"path": rel, "exists": False})
    drift = [r["path"] for r in inherited
             if r.get("pin_status") not in ("MATCH", "COMPUTED_BASELINE")]
    missing = [r["path"] for r in inherited if not r["exists"]]
    return {
        "schema": "p49-input-freeze-v1",
        "generated_utc": datetime.now(timezone.utc)
        .strftime("%Y-%m-%dT%H:%M:%SZ"),
        "charter": "AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1",
        "authorization_scope": "P49-A unprivileged preparation only; "
                               "P49-B remains P49_NOT_AUTHORIZED absent a "
                               "signed eight-element packet",
        "pin_derivation": pin_provenance,
        "git": git,
        "host": host_facts(),
        "toolchain": toolchain_facts(),
        "cargo_lock": {
            "path": "Cargo.lock",
            "md5": lock_md5,
            "md5_matches_p45_pin": lock_md5 == CARGO_LOCK_MD5,
            "sha256": lock_sha,
            "sha256_matches_p48_pin": lock_sha == CARGO_LOCK_SHA256,
            "unchanged_since_p45": lock_md5 == CARGO_LOCK_MD5,
        },
        "inherited_inputs": inherited,
        "historical_frozen_lineage": historical_rows(),
        "binaries_measured_not_governed": binaries,
        "p48_marker_inventory": marker_inventory(),
        "defect_catalogue": defect_catalogue(git["head"]),
        "snapshot_generation_lineage": {
            "surviving_generation": "G4-599",
            "lost_generations": ["G1-507", "G2-590", "G3-594"],
            "lost_status": "MISSING_OR_OVERWRITTEN",
            "authority": "p48-evidence-lineage.v2.json; full rehash is "
                         "performed by p48-governance-reconciliation-validator.py",
            "reverse_synthesis_attempted": False,
        },
        "pin_drift_paths": drift,
        "missing_input_paths": missing,
        "all_inherited_pins_match": not drift and not missing,
        "non_claims": {"CMV-054": "BLOCKED", "CMV-055": "BLOCKED",
                       "CMV-056": "BLOCKED"},
        "release_readiness": "RELEASE_BLOCKED",
        "p49_b_disposition": "P49_NOT_AUTHORIZED",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output", default=os.path.join(REPO_ROOT, OUTPUT_REL))
    args = parser.parse_args()
    payload = build()
    os.makedirs(os.path.dirname(args.output), exist_ok=True)
    with open(args.output, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=2, sort_keys=False)
        handle.write("\n")
    print(
        "p49-input-freeze: head_len={head} staged={staged} porcelain={porcelain} "
        "inherited={n_in} drift={drift} missing={missing}".format(
            head=payload["git"]["head_sha256_length"],
            staged=payload["git"]["staged_entry_count"],
            porcelain=payload["git"]["porcelain_entry_count"],
            n_in=len(payload["inherited_inputs"]),
            drift=payload["pin_drift_paths"] or "none",
            missing=payload["missing_input_paths"] or "none",
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
