#!/usr/bin/env python3
"""Independent LockGraph/version-preflight oracle for P17.

Independent generator of expected invariants for the P17 lockgraph direct-input
safety, compiler alignment preflight and three-scope wire-binding review. It
never imports, invokes or reads the Rust implementation; the Rust side only
CONSUMES the generated expectations and recomputes them with its own functions.

Experiments (P17 task §15):
  A  LockGraph entry reachability and direct-input verdicts (D1-D10)
  B  Patch preflight (admission status, isolated causality, matrix shape)
  C  Edge identity component audit and NORMALIZE precondition
  D  Version wire-location candidates and the fifteen-field envelope guard
  E  Run/Epoch recovery table (R1-R10)
  F  EventKey boundary under redelivery / dispatcher / region / owner changes
  G  Candidate version authority forgery (P17 task §11.3 supplement)

Scope and status:
  * outputs live under docs/implementation/drafts (unregistered draft area),
    never under spec/conformance, marked NOT_GOLDEN_FROZEN;
  * Python standard library only; every case carries provenance with
    freeze_eligibility=BLOCKED;
  * regenerating changes no frozen corpus.

Run from the repository root:
    python tools/lockgraph-preflight-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-lockgraph-preflight"
    / "lockgraph-preflight-oracle.json"
)

GENERATOR = "tools/lockgraph-preflight-oracle.py"

FROZEN_ENVELOPE_FIELD_COUNT = 15
FORBIDDEN_SIXTEENTH_FIELDS = ["family_version", "envelope_schema_version"]
EVENT_KEY_EXCLUSIONS = [
    "delivery_id",
    "transport_attempt",
    "dispatcher",
    "region",
    "received_at",
    "routing_metadata",
    "owner_generation",
]


def case(case_id, case_type, experiment, title, source_note, case_input, expected):
    """One independent oracle case with the P17 §15.7 provenance envelope."""
    return {
        "case_id": case_id,
        "case_type": case_type,
        "experiment": experiment,
        "title": title,
        "source": source_note,
        "input": case_input,
        "expected": expected,
        "generator_provenance": GENERATOR,
        "independence_basis": (
            "expected values authored from normative prose and the audited "
            "source surface; never copied from Rust output or digests"
        ),
        "freeze_eligibility": "BLOCKED",
        "actual_result": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


# --- Independent rule references (re-derived, not imported from Rust) -------

def reject_sixteenth_envelope_field(field_name, envelope_field_count):
    """Independent envelope guard: fifteen fields, no version scope inside."""
    if envelope_field_count != FROZEN_ENVELOPE_FIELD_COUNT:
        return "LEV-007"
    if field_name in FORBIDDEN_SIXTEENTH_FIELDS:
        return "LEV-007"
    return ""


def eventkey_review(event_key_fields):
    """Independent EventKey pollution rule."""
    for forbidden in EVENT_KEY_EXCLUSIONS:
        if forbidden in event_key_fields:
            return "LEV-014"
    return ""


def candidate_authority_claim(claims_canonical_authority):
    """Candidates never own canonical version authority."""
    return "LEV-013" if claims_canonical_authority else ""


# --- Experiment A: LockGraph entry / direct-input findings ------------------

ENTRY_FINDINGS = [
    # test_id, reachability, current verdict (authored from the source audit)
    ("D1", "PUBLIC_REACHABLE", "ACCEPTED_EMPTY"),
    ("D2", "PUBLIC_REACHABLE", "ACCEPTED_EDGE_SORTED"),
    ("D3", "STRUCTURALLY_UNREACHABLE", "DEDUPED_AT_UNIVERSE_INSERT"),
    ("D4", "PUBLIC_REACHABLE", "TWO_DISTINCT_DEPENDENCIES_RETAINED"),
    ("D5", "STRUCTURALLY_UNREACHABLE", "BLOCKED_MISSING_EDGE_CONTRACT"),
    ("D6", "PUBLIC_REACHABLE", "DETERMINISTIC_SORTED_MATERIAL"),
    ("D7", "STRUCTURALLY_UNREACHABLE", "NOT_CLOSED_OBSERVED_CYCLE_ARM_UNREACHABLE"),
    ("D8", "STRUCTURALLY_UNREACHABLE", "NOT_CLOSED_OBSERVED_CYCLE_ARM_UNREACHABLE"),
    ("D9", "PUBLIC_REACHABLE", "NOT_CLOSED_FAIL_CLOSED"),
    ("D10", "PUBLIC_REACHABLE", "EQUAL_REBUILD_OK_SUBSTITUTION_REFUSED"),
]


def experiment_a():
    return [
        case(
            f"ENT-{test_id}",
            "entry",
            "A",
            f"direct-input finding {test_id}",
            "independently authored P17 LockGraph entry vector",
            {"test_id": test_id},
            {
                "expected_reachability": reachability,
                "expected_verdict": verdict,
            },
        )
        for test_id, reachability, verdict in ENTRY_FINDINGS
    ]


# --- Experiment B: patch preflight ------------------------------------------

def experiment_b():
    rows = [
        case(
            "PF-01",
            "preflight",
            "B",
            "admission status is partial (AC1/AC5/AC7 unsatisfied)",
            "P17 task §7.3 eight admission conditions",
            {"check": "admission_status"},
            {"expected_status": "PATCH_PARTIAL"},
        ),
        case(
            "PF-02",
            "preflight",
            "B",
            "isolated digest causality stays unverified",
            "P17 task §7.4 (G-A/G-B root IR confound)",
            {"check": "isolated_causality"},
            {"expected_causality": "ISOLATED_DIGEST_CAUSALITY_UNVERIFIED"},
        ),
        case(
            "PF-03",
            "preflight",
            "B",
            "the alignment patch is not applied",
            "P17 task §2.2 patch prohibition",
            {"check": "patch_applied"},
            {"expected_applied": False},
        ),
        case(
            "PF-04",
            "preflight",
            "B",
            "no identity-semantic change on public legal input",
            "P17 task §18.1 compatibility proof",
            {"check": "public_identity_change"},
            {"expected_public_identity_change": False},
        ),
        case(
            "PF-05",
            "preflight",
            "B",
            "impact matrix covers D1-D10 plus G-A/G-B and G-C",
            "P17 task §7.2 matrix requirement",
            {"check": "impact_matrix_rows"},
            {"expected_rows": 12},
        ),
    ]
    return rows


# --- Experiment C: edge identity --------------------------------------------

EDGE_IDENTITY_EXPECTED = [
    ("dependency_kind", "BLOCKED_MISSING_SOURCE"),
    ("resolution_constraints", "BLOCKED_MISSING_SOURCE"),
    ("semantic_qualifiers", "BLOCKED_MISSING_SOURCE"),
    ("source_declaration", "EXCLUDED_WITH_EVIDENCE"),
]


def experiment_c():
    rows = [
        case(
            f"EI-0{index}",
            "edge-identity",
            "C",
            f"component audit for {component}",
            "P17 task §6 deep source review",
            {"check": "component", "component": component},
            {"expected_status": status},
        )
        for index, (component, status) in enumerate(EDGE_IDENTITY_EXPECTED, start=1)
    ]
    rows.append(
        case(
            "EI-05",
            "edge-identity",
            "C",
            "edge identity remains incomplete",
            "P17 task §6.3 closure condition",
            {"check": "completion"},
            {"expected_complete": False},
        )
    )
    rows.append(
        case(
            "EI-06",
            "edge-identity",
            "C",
            "three components stay undecided after P17",
            "P17 task §6.2 allowed outcomes",
            {"check": "undecided_count"},
            {"expected_undecided": 3},
        )
    )
    rows.append(
        case(
            "EI-07",
            "edge-identity",
            "C",
            "formal NORMALIZE precondition fails while components are open",
            "P17 task §6.3 fail-closed rule",
            {"check": "precondition"},
            {"expected_code": "LEV-003"},
        )
    )
    return rows


# --- Experiment D: version wire location ------------------------------------

def experiment_d():
    rows = []
    for index, candidate in enumerate(
        ["V-A_PINNED_BASELINE_SCHEMA_REF", "V-B_DURABLE_RECORD_CONTEXT", "V-C_VERSIONED_TYPE_IDENTITY"],
        start=1,
    ):
        rows.append(
            case(
                f"WL-0{index}",
                "wire-location",
                "D",
                f"candidate {candidate} is a known non-normative candidate",
                "P17 task §8.2/§8.4 candidate attributes",
                {
                    "candidate": candidate,
                    "envelope_field_count": 15,
                    "forbidden_field": "",
                    "expect_error": False,
                },
                {"expected_error": False},
            )
        )
    # Sixteenth-field attempts.
    rows.append(
        case(
            "WL-04",
            "wire-location",
            "D",
            "family_version as an envelope field is refused",
            "P17 task §8.3 no-sixteenth-field rule",
            {
                "candidate": "V-A_PINNED_BASELINE_SCHEMA_REF",
                "envelope_field_count": 15,
                "forbidden_field": "family_version",
                "expect_error": True,
            },
            {"expected_code": "LEV-007"},
        )
    )
    rows.append(
        case(
            "WL-05",
            "wire-location",
            "D",
            "envelope_schema_version as an envelope field is refused",
            "P17 task §8.3 no-sixteenth-field rule",
            {
                "candidate": "V-B_DURABLE_RECORD_CONTEXT",
                "envelope_field_count": 15,
                "forbidden_field": "envelope_schema_version",
                "expect_error": True,
            },
            {"expected_code": "LEV-007"},
        )
    )
    rows.append(
        case(
            "WL-06",
            "wire-location",
            "D",
            "a drifted sixteen-field envelope is refused",
            "P17 task §11.1 frozen fifteen fields",
            {
                "candidate": "V-C_VERSIONED_TYPE_IDENTITY",
                "envelope_field_count": 16,
                "forbidden_field": "",
                "expect_error": True,
            },
            {"expected_code": "LEV-007"},
        )
    )
    rows.append(
        case(
            "WL-07",
            "wire-location",
            "D",
            "an unknown candidate id cannot be classified",
            "P17 task §8.2 closed candidate set",
            {
                "candidate": "V-X_UNINVENTED",
                "envelope_field_count": 15,
                "forbidden_field": "",
                "expect_error": True,
            },
            {"expected_error": True},
        )
    )
    rows.append(
        case(
            "WL-08",
            "wire-location",
            "D",
            "the existing payload_schema_version field stays legal at fifteen",
            "P17 task §8.1 confirmed boundary",
            {
                "candidate": "V-A_PINNED_BASELINE_SCHEMA_REF",
                "envelope_field_count": 15,
                "forbidden_field": "payload_schema_version",
                "expect_error": False,
            },
            {"expected_error": False},
        )
    )
    # Self-check the independent envelope rule on known-candidate rows; the
    # unknown-candidate row tests the closed candidate set, not this rule.
    known_candidates = {
        "V-A_PINNED_BASELINE_SCHEMA_REF",
        "V-B_DURABLE_RECORD_CONTEXT",
        "V-C_VERSIONED_TYPE_IDENTITY",
    }
    for row in rows:
        case_input = row["input"]
        if case_input["candidate"] not in known_candidates:
            continue
        independent = reject_sixteenth_envelope_field(
            case_input["forbidden_field"], case_input["envelope_field_count"]
        )
        if case_input["expect_error"]:
            assert independent == row["expected"].get("expected_code", "LEV-007"), row
        else:
            assert independent == "", row
    return rows


# --- Experiment E: Run/Epoch recovery ---------------------------------------

RECOVERY_EXPECTED = [
    ("R1", "REPLAY_PROCEED"),
    ("R2", "CHECKPOINT_REJECTED_FALLBACK"),
    ("R3", "HARD_FAIL"),
    ("R4", "CHECKPOINT_REJECTED"),
    ("R5", "HARD_FAIL"),
    ("R6", "UPCAST_PATH_ENTERED"),
    ("R7", "REPLAY_PROCEED"),
    ("R8", "EPOCH_ISOLATED_REPLAY"),
    ("R9", "MISSING_CONTEXT_REJECTED"),
    ("R10", "CONFLICT_REJECTED"),
]


def experiment_e():
    return [
        case(
            f"REC-{scenario}",
            "epoch-replay",
            "E",
            f"recovery scenario {scenario}",
            "P17 task §10.1 recovery boundary",
            {"scenario": scenario},
            {"expected_verdict": verdict},
        )
        for scenario, verdict in RECOVERY_EXPECTED
    ]


# --- Experiment F: EventKey boundary ----------------------------------------

EVENTKEY_VECTORS = [
    ("EK-01", ["run_id", "execution_epoch", "logical_occurrence_binding",
               "producer_identity", "semantic_uniqueness_slot",
               "event_specific_correlation"], ""),
    ("EK-02", ["run_id", "delivery_id"], "LEV-014"),
    ("EK-03", ["run_id", "transport_attempt"], "LEV-014"),
    ("EK-04", ["run_id", "dispatcher"], "LEV-014"),
    ("EK-05", ["run_id", "region"], "LEV-014"),
    ("EK-06", ["run_id", "received_at", "routing_metadata"], "LEV-014"),
    ("EK-07", ["run_id", "owner_generation"], "LEV-014"),
]


def experiment_f():
    rows = []
    for case_id, fields, expected_code in EVENTKEY_VECTORS:
        assert eventkey_review(fields) == expected_code
        rows.append(
            case(
                case_id,
                "eventkey",
                "F",
                f"EventKey pollution vector {case_id}",
                "P17 task §12.2/§12.3 idempotency boundary",
                {"event_key_fields": fields},
                {"expected_code": expected_code},
            )
        )
    return rows


# --- Experiment G: candidate version authority forgery ----------------------

def experiment_g():
    return [
        case(
            f"CF-{index:02}",
            "authority",
            "G",
            f"candidate forgery scenario {index}",
            "P17 task §11.3 candidate version authority",
            {"scenario": f"CF-{index:02}", "claims_canonical_authority": True},
            {"expected_code": candidate_authority_claim(True)},
        )
        for index in range(1, 9)
    ]


def build_corpus():
    cases = []
    for builder in (
        experiment_a,
        experiment_b,
        experiment_c,
        experiment_d,
        experiment_e,
        experiment_f,
        experiment_g,
    ):
        cases.extend(builder())
    return {
        "schema": "agentflow.internal.lockgraph-preflight-oracle/1-draft",
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "generator_implementation": GENERATOR,
        "generator_dependencies": ["python3-stdlib"],
        "case_count": len(cases),
        "cases": cases,
    }


def main():
    corpus = build_corpus()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n")
    counts = {}
    for row in corpus["cases"]:
        counts[row["experiment"]] = counts.get(row["experiment"], 0) + 1
    print(f"wrote {OUT.relative_to(ROOT)}")
    print(f"cases={corpus['case_count']} per_experiment={dict(sorted(counts.items()))}")
    blocked = all(row["freeze_eligibility"] == "BLOCKED" for row in corpus["cases"])
    print(f"freeze_eligibility_blocked={blocked}")


if __name__ == "__main__":
    main()
