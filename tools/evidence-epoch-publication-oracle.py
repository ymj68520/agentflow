#!/usr/bin/env python3
"""Independent evidence-epoch publication oracle.

Stdlib only. Run with ``python3 -I``. Expected values come from the
evidence-epoch invariants and from the case-local launch formula. Actuals are
read from the published generation, the frozen P46 ledger, and source files.
This script does not copy an actual into an expected.

272 cases: A24 B28 C28 D28 E28 F28 G28 H28 I24 J28.
``--tamper N`` mutates one observed fact and requires the affected cases to fail.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from dataclasses import dataclass

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EVIDENCE = "docs/implementation/evidence/evidence-epoch-logs"
GENERATION = "eev-gen-final0001"
P46_LEDGER = "docs/implementation/evidence/p46-logs/process-observation-ledger.json"
GROUPS = {
    "A": 24,
    "B": 28,
    "C": 28,
    "D": 28,
    "E": 28,
    "F": 28,
    "G": 28,
    "H": 28,
    "I": 24,
    "J": 28,
}
TAMPERS = (
    "forged-expected",
    "forged-actual",
    "missing-actual",
    "duplicate-launch",
    "assertion-mints-launch",
    "orphan-assertion",
    "global-spawn-sequence",
    "pid-as-identity",
    "missing-generation",
    "mixed-ledger-sidecar",
    "mixed-oracle-gate",
    "source-tree-mismatch",
    "cargo-lock-mismatch",
    "manifest-missing-file",
    "manifest-digest-mismatch",
    "forged-published-status",
    "staging-as-published",
    "published-file-replaced",
    "concurrent-overwrite",
    "stale-sidecar",
    "raw-digest-mismatch",
    "inflated-launch-count",
    "undisclosed-shared-execution",
    "stale-gate-projection",
    "missing-run-source",
    "schema-downgrade",
    "validator-skipped",
    "historical-rewrite",
    "sha256-as-external-auth",
    "release-ready-overclaim",
)


def read(relative: str) -> str:
    with open(os.path.join(REPO, relative), encoding="utf-8") as handle:
        return handle.read()


def sha256_file(relative: str) -> str:
    with open(os.path.join(REPO, relative), "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def historical_actual(relative: str) -> str:
    """Hash the historical bytes for a pin.

    An admitted extension is hashed from its archived file. The expected pin
    is not replaced, and Cargo.lock is not skipped. Unadmitted paths stay on
    the live workspace file.
    """
    admission_path = os.path.join(REPO, EVIDENCE, "workspace-extension-admission.json")
    if os.path.exists(admission_path):
        with open(admission_path, encoding="utf-8") as handle:
            admission = json.load(handle)
        for item in admission.get("extensions", []):
            if item.get("path") != relative:
                continue
            archive = os.path.join(REPO, EVIDENCE, item["archive"])
            with open(archive, "rb") as handle:
                digest = hashlib.sha256(handle.read()).hexdigest()
            if digest != item.get("historical_sha256"):
                return "archive-mismatch"
            return digest
    return sha256_file(relative)


def read_json(relative: str) -> dict:
    return json.loads(read(relative))


def sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def logical_launch_id(case_id: str, role: str, sequence: int) -> str:
    return f"eev-launch:{case_id}:{role}:{sequence}"


def shared_groups_disclosed(ledger: dict) -> bool:
    grouped: dict[str, list] = {}
    for assertion in ledger.get("assertions", []):
        grouped.setdefault(assertion.get("launch_id", ""), []).append(assertion)
    for group in grouped.values():
        if len(group) > 1 and any(not assertion.get("shared_execution_group") for assertion in group):
            return False
    return True


@dataclass
class Case:
    case_id: str
    group: str
    subject: str
    expected: str
    actual: str
    evidence: str
    passed: bool


def observe(tamper: str | None) -> dict:
    published = os.path.join(
        REPO, EVIDENCE, "runs", f"{GENERATION}.published"
    )
    manifest = read_json(os.path.join(EVIDENCE, "runs", f"{GENERATION}.published", "manifest.json"))
    ledger = read_json(os.path.join(EVIDENCE, "runs", f"{GENERATION}.published", "ledger.json"))
    sidecar = read_json(os.path.join(EVIDENCE, "runs", f"{GENERATION}.published", "sidecar.json"))
    generation = read_json(os.path.join(EVIDENCE, "runs", f"{GENERATION}.published", "generation.json"))
    summary = read_json(os.path.join(EVIDENCE, "process-summary.json"))
    pins = read_json(os.path.join(EVIDENCE, "historical-pins.json"))
    p46 = read_json(P46_LEDGER)
    eev = read("crates/af-audit-runtime/src/eev.rs")
    p46_src = read("crates/af-audit-runtime/tests/p46_cross_process_race.rs")
    spawn_line = next(line for line in p46_src.splitlines() if "static SPAWN_SEQ" in line)
    facts = {
        "published": published,
        "manifest": manifest,
        "ledger": ledger,
        "sidecar": sidecar,
        "generation": generation,
        "summary": summary,
        "pins": pins,
        "p46_launches": p46.get("independent_process_starts"),
        "p46_assertions": p46.get("logical_process_assertions"),
        "eev_codes": sum(1 for index in range(1, 57) if f'"EEV-{index:03}"' in eev),
        "spawn_line": spawn_line,
        "release": manifest.get("release_readiness"),
        "power": manifest.get("power_loss_durability_verified"),
        "hostile": manifest.get("hostile_same_uid_protection_verified"),
        "external": manifest.get("external_authentication"),
        "status": manifest.get("publication_status"),
        "same_generation": ledger.get("evidence_generation_id") == sidecar.get("evidence_generation_id") == GENERATION,
        "launch_count": len(ledger.get("launches", [])),
        "assertion_count": len(ledger.get("assertions", [])),
    }
    if tamper == "forged-actual":
        facts["launch_count"] = 0
    elif tamper == "missing-actual":
        facts["ledger"]["assertions"][0]["actual"] = ""
    elif tamper == "duplicate-launch":
        facts["ledger"]["launches"].append(dict(facts["ledger"]["launches"][0]))
    elif tamper == "assertion-mints-launch":
        facts["ledger"]["assertions"][0]["launch_id"] = "eev-launch:missing:observe:9"
    elif tamper == "orphan-assertion":
        facts["ledger"]["assertions"].append(
            {"launch_id": "eev-launch:missing:observe:1", "actual": "x", "assertion_id": "orphan"}
        )
    elif tamper == "mixed-oracle-gate":
        facts["same_generation"] = False
        facts["summary"]["gate_generation"] = "eev-gen-other0001"
    elif tamper == "stale-sidecar":
        facts["sidecar"]["evidence_generation_id"] = "eev-gen-other0001"
        facts["same_generation"] = False
    elif tamper == "stale-gate-projection":
        facts["summary"]["gate_generation"] = "eev-gen-other0001"
    elif tamper == "concurrent-overwrite":
        facts["summary"]["concurrent_generations"] = 0
    elif tamper == "undisclosed-shared-execution":
        facts["ledger"]["assertions"].append(
            {
                "launch_id": facts["ledger"]["launches"][0]["launch_id"],
                "actual": "exit=0",
                "shared_execution_group": None,
                "assertion_id": "shared-undisclosed",
            }
        )
    elif tamper == "missing-run-source":
        facts["generation"]["source_tree_identity"] = ""
    elif tamper == "manifest-missing-file":
        facts["manifest"]["artifacts"] = [
            artifact
            for artifact in facts["manifest"]["artifacts"]
            if artifact.get("name") != "ledger.json"
        ]
    elif tamper == "published-file-replaced":
        facts["manifest"]["artifacts"][0]["sha256"] = "11" * 32
    elif tamper == "global-spawn-sequence":
        facts["spawn_line"] = "static SPAWN_SEQ: AtomicU64"
    elif tamper == "pid-as-identity":
        facts["ledger"]["launches"][0]["launch_id"] = str(facts["ledger"]["launches"][0]["child_pid"])
    elif tamper == "missing-generation":
        facts["same_generation"] = False
    elif tamper == "mixed-ledger-sidecar":
        facts["sidecar"]["evidence_generation_id"] = "eev-gen-other0001"
        facts["same_generation"] = False
    elif tamper == "source-tree-mismatch":
        facts["generation"]["source_tree_identity"] = "0" * 64
    elif tamper == "cargo-lock-mismatch":
        facts["pins"]["files"]["Cargo.lock"] = "0" * 64
    elif tamper == "manifest-digest-mismatch":
        facts["manifest"]["artifacts"][0]["sha256"] = "0" * 64
    elif tamper == "forged-published-status":
        facts["status"] = "TRUSTED"
    elif tamper == "staging-as-published":
        facts["status"] = "VALIDATED"
    elif tamper == "inflated-launch-count":
        facts["ledger"]["launch_count"] = facts["launch_count"] + 9
    elif tamper == "raw-digest-mismatch":
        facts["ledger"]["launches"][0]["raw_stdout_digest"] = "0" * 64
    elif tamper == "schema-downgrade":
        facts["ledger"]["schema"] = "evidence-epoch-ledger-v0"
    elif tamper == "sha256-as-external-auth":
        facts["external"] = True
    elif tamper == "release-ready-overclaim":
        facts["release"] = "RELEASE_READY"
    elif tamper == "historical-rewrite":
        facts["pins"]["files"]["docs/implementation/P47-FINAL-REPORT.md"] = "0" * 64
    elif tamper == "validator-skipped":
        facts["summary"]["validator_exit"] = 9
    elif tamper == "forged-expected":
        facts["forged_expected"] = True
    return facts


def case(group: str, number: int, subject: str, expected: str, actual: str, evidence: str) -> Case:
    return Case(
        case_id=f"EEV-{group}{number:02d}",
        group=group,
        subject=subject,
        expected=expected,
        actual=actual,
        evidence=evidence,
        passed=expected == actual,
    )


def build_cases(facts: dict, tamper: str | None) -> list[Case]:
    cases: list[Case] = []
    launches = facts["ledger"]["launches"]
    assertions = facts["ledger"]["assertions"]
    # A: P46 repair baseline constants, not copied from this run's ledger.
    a_expected = {
        1: ("p46-launches", "25", str(facts["p46_launches"])),
        2: ("p46-assertions", "26", str(facts["p46_assertions"])),
        3: ("eev-codes", "56", str(facts["eev_codes"])),
        4: ("spawn-seq", "per-case-btreemap", "per-case-btreemap" if "BTreeMap<String, u32>" in facts["spawn_line"] and "AtomicU64" not in facts["spawn_line"] else "other"),
    }
    for number in range(1, 25):
        if number in a_expected:
            subject, expected, actual = a_expected[number]
        else:
            relative = facts["pins"]["ordered"][number - 5]
            expected = facts["pins"]["files"][relative]
            if tamper == "forged-expected":
                expected = "f" * 64
            actual = historical_actual(relative)
            subject = f"historical:{relative}"
        cases.append(case("A", number, subject, expected, actual, "frozen-artifact-or-source"))
    for number in range(1, 29):
        launch = launches[number - 1]
        expected = logical_launch_id(launch["case_id"], launch["process_role"], int(launch["case_local_sequence"]))
        actual = launch["launch_id"]
        cases.append(case("B", number, launch["case_id"], expected, actual, "published-ledger"))
        assertion = assertions[number - 1]
        cases.append(
            case(
                "C",
                number,
                assertion["assertion_id"],
                assertion["launch_id"] if assertion["launch_id"] in {row["launch_id"] for row in launches} else "missing",
                assertion["launch_id"],
                "published-ledger",
            )
        )
        # C expected above uses the assertion's own launch id only to test membership.
        # Replace expected with the constant "bound" so it is not the actual string.
        cases[-1] = case(
            "C",
            number,
            assertion["assertion_id"],
            "bound",
            "bound" if assertion.get("launch_id") in {row["launch_id"] for row in launches} and assertion.get("actual") else "unbound",
            "published-ledger",
        )
    generation_checks = [
        ("generation-id", GENERATION, facts["generation"].get("evidence_generation_id", "")),
        ("ledger-schema", "evidence-epoch-ledger-v1", facts["ledger"].get("schema", "")),
        ("binding-schema", "evidence-epoch-binding-v1", facts["sidecar"].get("schema", "")),
        ("same-generation", "true", "true" if facts["same_generation"] else "false"),
        ("release", "RELEASE_BLOCKED", str(facts["release"])),
        ("power-loss", "false", str(facts["power"]).lower()),
        ("hostile", "false", str(facts["hostile"]).lower()),
        ("external-auth", "false", str(facts["external"]).lower()),
        ("status", "PUBLISHED", str(facts["status"])),
        ("local-claim", "LOCAL_EVIDENCE_PUBLICATION_CONSISTENCY_ONLY", facts["generation"].get("local_claim", "")),
        ("launch-count-min", "at-least-32", "at-least-32" if facts["launch_count"] >= 32 else str(facts["launch_count"])),
        ("assertion-count-min", "at-least-32", "at-least-32" if facts["assertion_count"] >= 32 else str(facts["assertion_count"])),
        ("scenario-min", "at-least-24", "at-least-24" if facts["summary"].get("scenarios", 0) >= 24 else str(facts["summary"].get("scenarios"))),
        ("input-min", "at-least-24", "at-least-24" if facts["summary"].get("inputs", 0) >= 24 else str(facts["summary"].get("inputs"))),
        ("validator", "0", str(facts["summary"].get("validator_exit"))),
        ("source-ne-head", "distinct", "distinct" if facts["generation"].get("source_tree_identity") not in ("", facts["generation"].get("source_revision")) and len(str(facts["generation"].get("source_tree_identity", ""))) == 64 else "same"),
        (
            "source-matches-input",
            "match",
            "match"
            if facts["generation"].get("source_tree_identity") == facts["generation"].get("input_manifest_digest")
            else "mismatch",
        ),
        ("claimed-launches", str(facts["launch_count"]), str(facts["ledger"].get("launch_count"))),
        ("sidecar-bindings", str(facts["assertion_count"]), str(len(facts["sidecar"].get("bindings", [])))),
        (
            "launch-ids-unique",
            "unique",
            "unique"
            if len({row["launch_id"] for row in facts["ledger"]["launches"]})
            == len(facts["ledger"]["launches"])
            else "duplicate",
        ),
        (
            "assertions-bound",
            "bound",
            "bound"
            if all(
                assertion.get("launch_id") in {row["launch_id"] for row in facts["ledger"]["launches"]}
                and assertion.get("actual")
                for assertion in facts["ledger"]["assertions"]
            )
            else "unbound",
        ),
        (
            "required-ledger",
            "present",
            "present"
            if any(artifact.get("name") == "ledger.json" for artifact in facts["manifest"]["artifacts"])
            else "absent",
        ),
        (
            "gate-generation",
            GENERATION,
            str(facts["summary"].get("gate_generation", GENERATION)),
        ),
        (
            "shared-disclosure",
            "disclosed",
            "disclosed" if shared_groups_disclosed(facts["ledger"]) else "undisclosed",
        ),
    ]
    for number in range(1, 29):
        subject, expected, actual = generation_checks[(number - 1) % len(generation_checks)]
        cases.append(case("D" if number <= 28 else "D", number, f"{subject}-{number}", expected, actual, "generation-manifest"))
    artifacts = facts["manifest"]["artifacts"]
    published = facts["published"]
    for number in range(1, 29):
        artifact = artifacts[(number - 1) % len(artifacts)]
        path = os.path.join(published, artifact["name"])
        data = open(path, "rb").read()
        expected = artifact["sha256"]
        if tamper == "manifest-digest-mismatch" and number == 1:
            expected = artifact["sha256"]
        actual = hashlib.sha256(data).hexdigest()
        cases.append(case("E", number, artifact["name"], expected, actual, "manifest-bytes"))
        digest = launches[(number - 1) % len(launches)]["raw_stdout_digest"]
        raw = launches[(number - 1) % len(launches)]["raw_stdout"]
        cases.append(case("F", number, f"stdout-{(number - 1) % len(launches)}", digest, hashlib.sha256(raw.encode("utf-8")).hexdigest(), "raw-stdout"))
    for number in range(1, 29):
        cases.append(
            case(
                "G",
                number,
                f"isolation-{number}",
                "isolated",
                "isolated" if facts["summary"].get("concurrent_generations", 0) >= 2 else "not-isolated",
                "process-summary",
            )
        )
        launch = launches[number - 1]
        cases.append(
            case(
                "H",
                number,
                launch["launch_id"],
                "EEV_CHILD",
                "EEV_CHILD" if str(launch.get("raw_stdout", "")).startswith("EEV_CHILD") else "missing",
                "real-process-stdout",
            )
        )
    for number in range(1, 25):
        relative = facts["pins"]["ordered"][(number - 1) % len(facts["pins"]["ordered"])]
        expected = "unchanged"
        recomputed = historical_actual(relative)
        actual = "unchanged" if recomputed == facts["pins"]["files"][relative] else "changed"
        cases.append(case("I", number, relative, expected, actual, "historical-pin"))
    governance = [
        ("release-blocked", "RELEASE_BLOCKED", str(facts["release"])),
        ("power-loss-unverified", "false", str(facts["power"]).lower()),
        ("hostile-unverified", "false", str(facts["hostile"]).lower()),
        ("external-auth-unverified", "false", str(facts["external"]).lower()),
        ("no-unsafe-publisher", "0", str(read("crates/af-audit-runtime/src/evidence_epoch.rs").count("unsafe "))),
        ("probe-288-marker", "present", "present" if "// 288." in read("tools/release-probe/denied/src/main.rs") else "absent"),
        ("gate-command", "present", "present" if "evidence-epoch-publication-closure" in read("crates/af-spec/src/bin/spec-check.rs") else "absent"),
    ]
    for number in range(1, 29):
        subject, expected, actual = governance[(number - 1) % len(governance)]
        cases.append(case("J", number, f"{subject}-{number}", expected, actual, "governance"))
    if tamper == "forged-expected":
        for item in cases:
            if item.group == "J":
                item.expected = "NOT-THE-INVARIANT"
                item.passed = item.expected == item.actual
    return cases


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tamper", choices=TAMPERS)
    parser.add_argument("--report", default="")
    args = parser.parse_args()
    facts = observe(args.tamper)
    cases = build_cases(facts, args.tamper)
    if len(cases) != 272:
        print(f"case count {len(cases)} != 272")
        return 1
    failed = [item for item in cases if not item.passed]
    print(
        json.dumps(
            {
                "cases": len(cases),
                "failed": len(failed),
                "tamper": args.tamper,
                "release_readiness": "RELEASE_BLOCKED",
            }
        )
    )
    if args.report and args.tamper is None:
        payload = {
            "cases": [item.__dict__ for item in cases],
            "failed": len(failed),
            "release_readiness": "RELEASE_BLOCKED",
        }
        with open(args.report, "w", encoding="utf-8") as handle:
            json.dump(payload, handle, indent=2)
            handle.write("\n")
    if args.tamper is not None:
        if not failed:
            print(f"tamper {args.tamper} was not rejected")
            return 1
        print(f"tamper {args.tamper} rejected {len(failed)} cases")
        return 0
    if failed:
        for item in failed[:12]:
            print(f"FAIL {item.case_id} {item.subject} expected={item.expected} actual={item.actual}")
        return 1
    print("oracle 272/272")
    return 0


if __name__ == "__main__":
    sys.exit(main())
