#!/usr/bin/env python3
"""Independent validator for the P46 evidence-repair artifacts (R1/R2/R3).

Stdlib only, run with ``python3 -I``. It recomputes, from source artifacts
rather than from summary counters:

* the v2 process ledger split tables (launches vs assertions), raw-byte
  SHA-256 digests, verdict rules, shared-group consistency and every summary
  counter (AF-PHASE-P46-EVIDENCE-REPAIR@1 R1);
* the oracle execution-binding sidecar, including case -> assertion -> launch
  resolution, honest reclassifications and cross-run hash binding (R2);
* the R3 XP45-01 normalization wording in the reconciliation document;
* append-only preservation of the archived v1 ledger and the P45 corpus.

``--self-check`` runs every negative mode in an isolated temp tree: each
forged artifact must be rejected. The repo's own files are never modified.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

LEDGER = "docs/implementation/evidence/p46-logs/process-observation-ledger.json"
SIDECAR = "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json"
ORACLE = (
    "docs/implementation/drafts/runtime-mutation-linearization-evidence/"
    "mutation-linearization-oracle.json"
)
ARCHIVE_LEDGER = (
    "docs/implementation/evidence/p46-repair-logs/archive-pre-repair/"
    "process-observation-ledger.v1.json"
)
ARCHIVE_CHECKSUMS = (
    "docs/implementation/evidence/p46-repair-logs/archive-pre-repair/SHA256SUMS"
)
ADDENDUM = "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json"
RECONCILIATION_DOC = "docs/implementation/P46-P45-PROCESS-EVIDENCE-RECONCILIATION.md"
GATE_ORACLE = "crates/af-spec/src/runtime_mutation_linearization_evidence/oracle.rs"
RUNTIME_TEST_LOG = "docs/implementation/evidence/p46-logs/03-runtime-tests.log"
GATE_LOG = "docs/implementation/evidence/p46-logs/06-gate-linearization.log"

MIN_LAUNCHES = 24
MIN_SCENARIOS = 16
PROCESS_CASE_TOTAL = 52
DIRECTLY_BOUND = 25
HONESTLY_RECLASSIFIED = 27
LAUNCH_FIELDS = {
    "launch_id",
    "case_id",
    "scenario_id",
    "child_pid",
    "parent_pid",
    "command_role",
    "command_argv",
    "input_digest",
    "process_start_observed",
    "process_end_observed",
    "phase_barrier",
    "exit_status",
    "raw_stdout",
    "raw_stderr",
    "raw_stdout_digest",
    "raw_stderr_digest",
    "file_state_before",
    "file_state_after",
    "evidence_level",
    "raw_byte_verification",
}
ASSERTION_FIELDS = {
    "assertion_id",
    "case_id",
    "scenario_id",
    "launch_id",
    "parsed_actual",
    "expected",
    "verdict",
    "cleanup_result",
    "evidence_level",
    "shared_execution_group",
}


class ValidationFailure(Exception):
    pass


def read(root: str, relative: str) -> str:
    with open(os.path.join(root, relative), encoding="utf-8", errors="replace") as handle:
        return handle.read()


def read_json(root: str, relative: str) -> dict:
    with open(os.path.join(root, relative), encoding="utf-8") as handle:
        return json.load(handle)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(root: str, relative: str) -> str:
    return sha256_bytes(read(root, relative).encode("utf-8"))


def verdict_for(assertion: dict, launch_by_id: dict) -> str:
    """Replicates the Rust harness assertion_verdict rule."""
    expected = assertion["expected"]
    parsed = assertion["parsed_actual"]
    if expected == "NOT_RUN":
        return "PASS"  # the ledger records crash_experiment_gate=ABSENT
    if expected == parsed:
        return "PASS"
    if expected == "OK":
        launch = launch_by_id[assertion["launch_id"]]
        if "status=OK" in launch["raw_stdout"]:
            return "PASS"
    return "FAIL"


def validate_ledger(root: str) -> dict:
    ledger = read_json(root, LEDGER)
    if ledger.get("schema") != "p46-process-observation-ledger-v2":
        raise ValidationFailure("ledger schema is not p46-process-observation-ledger-v2")
    launches = ledger.get("launches")
    assertions = ledger.get("assertions")
    if not isinstance(launches, list) or not isinstance(assertions, list):
        raise ValidationFailure("ledger lacks launches[]/assertions[] tables")
    if len(launches) < MIN_LAUNCHES:
        raise ValidationFailure(f"only {len(launches)} launches, need >= {MIN_LAUNCHES}")

    launch_ids: set[str] = set()
    pids: set[int] = set()
    inputs: set[str] = set()
    launch_by_id: dict[str, dict] = {}
    for launch in launches:
        missing = LAUNCH_FIELDS - launch.keys()
        if missing:
            raise ValidationFailure(f"launch {launch.get('launch_id')} missing {sorted(missing)}")
        launch_id = launch["launch_id"]
        if launch_id in launch_ids:
            raise ValidationFailure(f"duplicate launch_id {launch_id}; a launch was cloned")
        launch_ids.add(launch_id)
        pid = launch["child_pid"]
        if pid in pids:
            raise ValidationFailure(f"launch {launch_id} reuses child PID {pid}")
        pids.add(pid)
        if not launch["process_start_observed"] or not launch["process_end_observed"]:
            raise ValidationFailure(f"launch {launch_id} lacks start/end observation")
        if launch["raw_byte_verification"] != "RAW_VERIFIED":
            raise ValidationFailure(f"launch {launch_id} is not RAW_VERIFIED")
        for raw_field, digest_field in (
            ("raw_stdout", "raw_stdout_digest"),
            ("raw_stderr", "raw_stderr_digest"),
        ):
            recorded = launch[digest_field]
            recomputed = sha256_bytes(launch[raw_field].encode("utf-8"))
            if recorded != recomputed:
                raise ValidationFailure(
                    f"launch {launch_id} {digest_field} does not recompute from raw bytes"
                )
        inputs.add(launch["input_digest"])
        launch_by_id[launch_id] = launch

    assertion_ids: set[str] = set()
    scenarios: set[str] = set()
    actuals: set[str] = set()
    shared_refs = 0
    shared_groups: set[str] = set()
    group_keys: dict[tuple, set[str]] = {}
    for assertion in assertions:
        missing = ASSERTION_FIELDS - assertion.keys()
        if missing:
            raise ValidationFailure(
                f"assertion {assertion.get('assertion_id')} missing {sorted(missing)}"
            )
        assertion_id = assertion["assertion_id"]
        if assertion_id in assertion_ids:
            raise ValidationFailure(f"duplicate assertion_id {assertion_id}")
        assertion_ids.add(assertion_id)
        launch_id = assertion["launch_id"]
        if launch_id not in launch_ids:
            raise ValidationFailure(
                f"assertion {assertion_id} is an orphan: unknown launch {launch_id}"
            )
        if not assertion["parsed_actual"]:
            raise ValidationFailure(f"assertion {assertion_id} carries a blank parsed actual")
        recomputed_verdict = verdict_for(assertion, launch_by_id)
        if recomputed_verdict != assertion["verdict"]:
            raise ValidationFailure(
                f"assertion {assertion_id} verdict {assertion['verdict']} != recomputed "
                f"{recomputed_verdict}"
            )
        scenarios.add(assertion["scenario_id"])
        actuals.add(assertion["parsed_actual"])
        group = assertion["shared_execution_group"]
        if group is not None:
            shared_refs += 1
            shared_groups.add(group)
            key = (
                group,
                assertion["scenario_id"],
                assertion["expected"],
                launch_by_id[launch_id]["input_digest"],
            )
            group_keys.setdefault(key, set()).add(launch_id)
    for key, bound in group_keys.items():
        if len(bound) > 1:
            raise ValidationFailure(
                f"group {key[0]} splits identical observation {key[1]}/{key[2]} across "
                f"physical launches {sorted(bound)}"
            )

    expected_counters = {
        "independent_process_starts": len(launches),
        "spawn_event_count": len(launches),
        "logical_process_assertions": len(assertions),
        "total_assertion_count": len(assertions),
        "unique_launch_ids": len(launch_ids),
        "unique_scenarios": len(scenarios),
        "unique_inputs": len(inputs),
        "unique_actual_observations": len(actuals),
        "shared_execution_reference_count": shared_refs,
        "shared_execution_group_count": len(shared_groups),
    }
    for field, expected in expected_counters.items():
        if ledger.get(field) != expected:
            raise ValidationFailure(
                f"summary {field}={ledger.get(field)} but tables recompute {expected}"
            )
    if len(scenarios) < MIN_SCENARIOS or len(inputs) < MIN_SCENARIOS:
        raise ValidationFailure("ledger needs >= 16 unique scenarios and inputs")
    legacy = ledger.get("legacy_v1_reconciliation", {})
    if (
        legacy.get("v1_claimed_independent_process_starts") != 26
        or legacy.get("actual_independent_process_starts") != 25
        or legacy.get("v1_artifact_is_append_only") is not True
    ):
        raise ValidationFailure("legacy v1 reconciliation block is missing or rewritten")
    if ledger.get("crash_experiment_gate") != "ABSENT":
        raise ValidationFailure("crash experiment gate must be ABSENT in acceptance runs")
    return ledger


def validate_sidecar(root: str, ledger: dict) -> dict:
    sidecar = read_json(root, SIDECAR)
    if sidecar.get("schema") != "p46-oracle-execution-bindings-v2":
        raise ValidationFailure("sidecar schema is not p46-oracle-execution-bindings-v2")
    generated = sidecar.get("generated_from", {})
    if generated.get("ledger_sha256") != sha256_file(root, LEDGER):
        raise ValidationFailure(
            "sidecar generated_from.ledger_sha256 does not match the current ledger "
            "(cross-run result reuse / misbinding)"
        )
    summary = sidecar.get("summary", {})
    if (
        summary.get("process_cases_total") != PROCESS_CASE_TOTAL
        or summary.get("directly_bound") != DIRECTLY_BOUND
        or summary.get("honestly_reclassified") != HONESTLY_RECLASSIFIED
        or summary.get("unresolved") != 0
    ):
        raise ValidationFailure(f"sidecar summary counters wrong: {summary}")
    bindings = sidecar.get("bindings", [])
    if len(bindings) != PROCESS_CASE_TOTAL:
        raise ValidationFailure("sidecar must carry one binding per E/H process case")
    launch_ids = {row["launch_id"] for row in ledger["launches"]}
    assertion_ids = {row["assertion_id"] for row in ledger["assertions"]}
    seen_cases: set[str] = set()
    direct = 0
    reclassified = 0
    for row in bindings:
        case_id = row["case_id"]
        if case_id in seen_cases:
            raise ValidationFailure(f"duplicate binding row for {case_id}")
        seen_cases.add(case_id)
        kind = row["binding_kind"]
        if kind == "DIRECT_LAUNCH":
            direct += 1
            if row["verification_type"] != "RUNTIME_PROCESS":
                raise ValidationFailure(f"{case_id}: direct binding must stay RUNTIME_PROCESS")
            if not row["launch_ids"]:
                raise ValidationFailure(f"{case_id}: direct binding names no launch")
            for launch_id in row["launch_ids"]:
                if launch_id not in launch_ids:
                    raise ValidationFailure(f"{case_id}: unknown launch {launch_id}")
            for assertion_id in row["assertion_ids"]:
                if assertion_id not in assertion_ids:
                    raise ValidationFailure(f"{case_id}: unknown assertion {assertion_id}")
        elif kind in {"RUNTIME_TEST", "MACHINE_EVIDENCE", "EVIDENCE"}:
            reclassified += 1
            if row["verification_type"] != kind:
                raise ValidationFailure(f"{case_id}: reclassification label mismatch")
            if not row.get("reclassification_reason"):
                raise ValidationFailure(f"{case_id}: reclassification lacks a reason")
            if not row.get("evidence_ref"):
                raise ValidationFailure(f"{case_id}: reclassification lacks evidence_ref")
        else:
            raise ValidationFailure(f"{case_id}: unknown binding kind {kind!r}")
    if direct != DIRECTLY_BOUND or reclassified != HONESTLY_RECLASSIFIED:
        raise ValidationFailure(
            f"binding counts wrong: direct={direct} reclassified={reclassified}"
        )
    table = sidecar.get("reclassification_table", [])
    if len(table) != HONESTLY_RECLASSIFIED:
        raise ValidationFailure("reclassification table must list every reclassified case")
    table_cases = {row["case_id"] for row in table}
    bound_cases = {
        row["case_id"] for row in bindings if row["binding_kind"] != "DIRECT_LAUNCH"
    }
    if table_cases != bound_cases:
        raise ValidationFailure("reclassification table does not match bindings")
    return sidecar


def validate_oracle_report(root: str, sidecar: dict) -> None:
    report = read_json(root, ORACLE)
    if report.get("schema") != "p46-mutation-linearization-oracle-v2":
        raise ValidationFailure("oracle report schema is not v2")
    cases = report.get("cases", [])
    if len(cases) != 264 or report.get("failed") != 0:
        raise ValidationFailure("oracle report must have 264 passing cases")
    by_type: dict[str, int] = {}
    sidecar_types = {row["case_id"]: row["verification_type"] for row in sidecar["bindings"]}
    for case in cases:
        by_type[case["verification_type"]] = by_type.get(case["verification_type"], 0) + 1
        if not case.get("evidence_ref"):
            raise ValidationFailure(f"case {case['case_id']} lacks an evidence_ref")
        if case["case_id"] in sidecar_types:
            if case["verification_type"] != sidecar_types[case["case_id"]]:
                raise ValidationFailure(
                    f"case {case['case_id']} type drifts between oracle and sidecar"
                )
    if by_type.get("RUNTIME_PROCESS") != DIRECTLY_BOUND:
        raise ValidationFailure("oracle RUNTIME_PROCESS count differs from sidecar")


def validate_evidence_refs(root: str, sidecar: dict) -> None:
    # Every RUST_TEST reference must name an existing test fn and a passing
    # line in the captured cargo log; every source symbol must exist.
    def check_ref(ref: dict, case_id: str) -> None:
        kind = ref.get("kind")
        if kind == "RUST_TEST":
            source = read(root, ref["file"])
            if f"fn {ref['function']}(" not in source:
                raise ValidationFailure(f"{case_id}: test fn {ref['function']} not found")
            log = read(root, ref["result_log"])
            pattern = ref["result_pattern"]
            if pattern not in log:
                raise ValidationFailure(f"{case_id}: result log lacks {pattern!r}")
        elif kind == "SOURCE_SYMBOL":
            if ref["symbol"] not in read(root, ref["file"]):
                raise ValidationFailure(f"{case_id}: symbol {ref['symbol']} not found")
        elif kind == "GATE_PREDICATE":
            if ref["verdict_id"] not in read(root, GATE_ORACLE):
                raise ValidationFailure(f"{case_id}: gate verdict {ref['verdict_id']} missing")
            log = read(root, GATE_LOG)
            if "oracle verdicts: total=18 failed=0" not in log:
                raise ValidationFailure(f"{case_id}: gate log does not show 18/18 verdicts")
        elif kind == "ARTIFACT":
            path = os.path.join(root, ref["path"])
            if not os.path.exists(path):
                raise ValidationFailure(f"{case_id}: artifact {ref['path']} missing")
            if "field" in ref and ref["field"]:
                field = ref["field"]
                if path.endswith(".toml"):
                    if field not in open(path, encoding="utf-8").read():
                        raise ValidationFailure(
                            f"{case_id}: manifest marker {field!r} absent in {ref['path']}"
                        )
                else:
                    try:
                        data = json.loads(open(path, encoding="utf-8").read())
                    except json.JSONDecodeError as failure:
                        raise ValidationFailure(
                            f"{case_id}: artifact {ref['path']} is not JSON ({failure})"
                        ) from failure
                    cursor = data
                    for part in field.split("."):
                        if not isinstance(cursor, dict) or part not in cursor:
                            raise ValidationFailure(
                                f"{case_id}: artifact field {field} absent"
                            )
                        cursor = cursor[part]
        elif kind == "LEDGER":
            launch_ids = {row["launch_id"] for row in read_json(root, LEDGER)["launches"]}
            for launch_id in ref.get("launch_ids", []):
                if launch_id not in launch_ids:
                    raise ValidationFailure(f"{case_id}: ledger launch {launch_id} unknown")
        else:
            raise ValidationFailure(f"{case_id}: unknown evidence ref kind {kind!r}")

    for row in sidecar["bindings"]:
        check_ref(row["evidence_ref"], row["case_id"])
    report = read_json(root, ORACLE)
    for case in report["cases"]:
        if case["group"] not in {"E", "H"}:
            check_ref(case["evidence_ref"], case["case_id"])


def validate_r3_wording(root: str) -> None:
    doc = read(root, RECONCILIATION_DOC)
    required = [
        "original_actual",
        "normalized_historical_actual",
        "p46_observed_actual",
        "normalization_method",
    ]
    for marker in required:
        if marker not in doc:
            raise ValidationFailure(f"R3 doc missing field {marker}")
    forbidden = "emitted by every P46 ledger record"
    if forbidden in doc:
        raise ValidationFailure("R3 doc still makes the universal P46 normalization claim")


def validate_append_only(root: str) -> None:
    archived = read(root, ARCHIVE_LEDGER)
    archived_ledger = json.loads(archived)
    if archived_ledger.get("schema") != "p46-process-observation-ledger-v1":
        raise ValidationFailure("archived ledger is not the v1 artifact")
    if len(archived_ledger.get("records", [])) != 26:
        raise ValidationFailure("archived v1 ledger must retain its 26 records")
    checksums = read(root, ARCHIVE_CHECKSUMS)
    archived_name = "./process-observation-ledger.v1.json"
    recorded = next(
        (line.split()[0] for line in checksums.splitlines() if line.endswith(archived_name)),
        None,
    )
    if recorded != sha256_bytes(archived.encode("utf-8")):
        raise ValidationFailure("archived v1 ledger drifted from its SHA256SUMS entry")
    addendum = read_json(root, ADDENDUM)
    corpus_hash = addendum.get("source_corpus_sha256")
    if corpus_hash:
        corpus_path = (
            "docs/implementation/drafts/runtime-cleanup-provenance/cleanup-provenance-oracle.json"
        )
        if sha256_file(root, corpus_path) != corpus_hash:
            raise ValidationFailure("P45 corpus no longer matches its addendum hash")


def validate(root: str) -> dict:
    ledger = validate_ledger(root)
    sidecar = validate_sidecar(root, ledger)
    validate_oracle_report(root, sidecar)
    validate_evidence_refs(root, sidecar)
    validate_r3_wording(root)
    validate_append_only(root)
    return {
        "launches": len(ledger["launches"]),
        "assertions": len(ledger["assertions"]),
        "process_cases_total": sidecar["summary"]["process_cases_total"],
        "directly_bound": sidecar["summary"]["directly_bound"],
        "honestly_reclassified": sidecar["summary"]["honestly_reclassified"],
        "unresolved": sidecar["summary"]["unresolved"],
    }


# --- negative self-check -------------------------------------------------

def forge_tree() -> str:
    """Symlinks the repo tree into a temp dir so one file can be replaced."""
    tmp = tempfile.mkdtemp(prefix="p46-validator-")
    root = os.path.join(tmp, "root")
    os.makedirs(root)
    for entry in os.listdir(REPO):
        os.symlink(os.path.join(REPO, entry), os.path.join(root, entry))
    return root


def shadow_path(root: str, relative: str) -> str:
    """Materializes the parent chain of ``relative`` as real directories.

    A symlinked directory is replaced once by a real directory whose entries
    are symlinks to the original siblings, so replacing the leaf file never
    writes through into the repository tree.
    """
    parts = relative.split(os.sep)
    current = root
    for part in parts[:-1]:
        nxt = os.path.join(current, part)
        if os.path.islink(nxt):
            target = os.readlink(nxt)
            os.unlink(nxt)
            os.makedirs(nxt)
            for entry in os.listdir(target):
                os.symlink(os.path.join(target, entry), os.path.join(nxt, entry))
        current = nxt
    return os.path.join(current, parts[-1])


def replace_file(root: str, relative: str, content: str) -> None:
    target = shadow_path(root, relative)
    if os.path.islink(target) or os.path.exists(target):
        os.unlink(target)
    with open(target, "w", encoding="utf-8") as handle:
        handle.write(content)


def load_ledger(root: str) -> dict:
    return read_json(root, LEDGER)


def write_ledger(root: str, ledger: dict) -> None:
    replace_file(root, LEDGER, json.dumps(ledger, indent=2) + "\n")


def write_sidecar(root: str, sidecar: dict) -> None:
    replace_file(root, SIDECAR, json.dumps(sidecar, indent=2) + "\n")


def expect_rejected(name: str, root: str) -> str:
    try:
        validate(root)
    except ValidationFailure as failure:
        return f"negative ok: {name} rejected ({failure})"
    raise AssertionError(f"negative {name} was NOT rejected")


def negative(name: str) -> str:
    root = forge_tree()
    ledger = load_ledger(root)
    sidecar = read_json(root, SIDECAR)
    if name == "r1-cloned-launch":
        clone = dict(ledger["launches"][0])
        clone["launch_id"] = "p46-launch-forged-clone"
        ledger["launches"].append(clone)
        write_ledger(root, ledger)
    elif name == "r1-forged-pid-digest":
        ledger["launches"][0]["child_pid"] = 424242
        ledger["launches"][0]["raw_stdout_digest"] = "0" * 64
        write_ledger(root, ledger)
    elif name == "r1-duplicate-assertion-as-launch":
        ledger["independent_process_starts"] = ledger["independent_process_starts"] + 1
        write_ledger(root, ledger)
    elif name == "r1-orphan-assertion":
        ledger["assertions"][0]["launch_id"] = "p46-launch-never-spawned"
        write_ledger(root, ledger)
    elif name == "r1-group-split":
        first, second = ledger["assertions"][0], ledger["assertions"][1]
        first["shared_execution_group"] = "forged-pair"
        second["shared_execution_group"] = "forged-pair"
        second["scenario_id"] = first["scenario_id"]
        second["expected"] = first["expected"]
        ledger["launches"][1]["input_digest"] = ledger["launches"][0]["input_digest"]
        write_ledger(root, ledger)
    elif name == "r1-v1-log-v2-summary":
        ledger["schema"] = "p46-process-observation-ledger-v1"
        write_ledger(root, ledger)
    elif name == "r2-missing-launch-binding":
        for row in sidecar["bindings"]:
            if row["binding_kind"] == "DIRECT_LAUNCH":
                row["launch_ids"] = []
                break
        write_sidecar(root, sidecar)
    elif name == "r2-cross-run-misbinding":
        sidecar["generated_from"]["ledger_sha256"] = "0" * 64
        write_sidecar(root, sidecar)
    elif name == "r2-tampered-digest":
        ledger["launches"][0]["raw_stdout"] = "P46_CLEANUP status=FORGED\n"
        write_ledger(root, ledger)
    elif name == "r2-wrong-code":
        target = next(a for a in ledger["assertions"] if a["expected"] == "CMV-017")
        target["parsed_actual"] = "NO_CANDIDATES"
        write_ledger(root, ledger)
    elif name == "r2-evidence-upgrade":
        row = next(
            row for row in sidecar["bindings"] if row["binding_kind"] == "RUNTIME_TEST"
        )
        row["verification_type"] = "RUNTIME_PROCESS"
        write_sidecar(root, sidecar)
    elif name == "r2-stale-result-reuse":
        # A new ledger run paired with the old sidecar: hash binding breaks.
        ledger["launches"][0]["raw_stdout"] = ledger["launches"][0]["raw_stdout"] + "\n"
        ledger["launches"][0]["raw_stdout_digest"] = sha256_bytes(
            ledger["launches"][0]["raw_stdout"].encode("utf-8")
        )
        write_ledger(root, ledger)
    elif name == "r2-false-raw-verified":
        ledger["launches"][0]["raw_stdout"] = ""
        write_ledger(root, ledger)
    elif name == "r3-normalization-overclaim":
        replace_file(
            root,
            RECONCILIATION_DOC,
            "the normalized string is emitted by every P46 ledger record.\n",
        )
    else:
        raise ValueError(f"unknown negative mode {name}")
    try:
        return expect_rejected(name, root)
    finally:
        shutil.rmtree(os.path.dirname(root), ignore_errors=True)


NEGATIVE_MODES = [
    "r1-cloned-launch",
    "r1-forged-pid-digest",
    "r1-duplicate-assertion-as-launch",
    "r1-orphan-assertion",
    "r1-group-split",
    "r1-v1-log-v2-summary",
    "r2-missing-launch-binding",
    "r2-cross-run-misbinding",
    "r2-tampered-digest",
    "r2-wrong-code",
    "r2-evidence-upgrade",
    "r2-stale-result-reuse",
    "r2-false-raw-verified",
    "r3-normalization-overclaim",
]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=REPO)
    parser.add_argument("--negative", choices=NEGATIVE_MODES, default=None)
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()

    if args.negative:
        print(negative(args.negative))
        return 0
    if args.self_check:
        # The negative harness must never write through into the repo: hash
        # every artifact it is allowed to forge before and after the run.
        guarded = [LEDGER, SIDECAR, ORACLE, RECONCILIATION_DOC]
        before = {path: sha256_file(REPO, path) for path in guarded}
        failures = 0
        for mode in NEGATIVE_MODES:
            try:
                print(negative(mode))
            except AssertionError as failure:
                print(f"SELF-CHECK FAIL: {failure}", file=sys.stderr)
                failures += 1
        after = {path: sha256_file(REPO, path) for path in guarded}
        if before != after:
            print("SELF-CHECK FAIL: negative harness modified a repository artifact", file=sys.stderr)
            return 1
        if failures:
            return 1
    summary = validate(args.root)
    print(
        "PASS: launches={launches} assertions={assertions} process_cases={process_cases_total} "
        "directly_bound={directly_bound} reclassified={honestly_reclassified} "
        "unresolved={unresolved}".format(**summary)
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
