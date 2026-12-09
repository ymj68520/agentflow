#!/usr/bin/env python3
"""Independent contract-alignment oracle for P16 (experiments A-F).

Independent generator of expected invariants for the P16 contract alignment
layer. It never imports, invokes or reads the Rust implementation; the Rust
side only CONSUMES the generated expectations and recomputes them with its
own functions for comparison.

Experiments:
  A  Duplicate edge identity and NORMALIZE properties
  B  Digest propagation relations (relation tokens only — real compiler
     hex values are asserted by af-compiler integration tests, not here)
  C  Version compatibility
  D  Versioned replay
  E  EventKey / DeliveryId boundary
  F  Candidate / committed authority

Scope and status (P16 task §12):
  * outputs live under docs/implementation/drafts (unregistered draft area),
    never under spec/conformance, marked NOT_GOLDEN_FROZEN;
  * Python standard library only; every case carries provenance with
    freeze_eligibility=BLOCKED;
  * regenerating changes no frozen corpus.

Run from the repository root:
    python tools/contract-alignment-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-contract-alignment/contract-alignment-oracle.json"
)

GENERATOR = "tools/contract-alignment-oracle.py"


def provenance(note, verdict_class):
    return {
        "input": "independently authored P16 alignment vector",
        "generator_implementation": GENERATOR,
        "generator_version": "python-stdlib/1",
        "reviewer_status": "INDEPENDENT_DRAFT",
        "freeze_eligibility": "BLOCKED",
        "verdict_class": verdict_class,
        "note": note,
    }


# --- Experiment A: independent normalization reference ----------------------

def detect_cycle(edges):
    adjacency = {}
    for target, deps in edges:
        adjacency.setdefault(target, []).extend(deps)
    visited, stack = set(), []

    def visit(node):
        if node in stack:
            return True
        if node in visited:
            return False
        stack.append(node)
        for nxt in adjacency.get(node, []):
            if visit(nxt):
                return True
        stack.pop()
        visited.add(node)
        return False

    return any(visit(node) for node in adjacency)


def normalize(edges):
    """Independent NORMALIZE reference: conflict/invalid first, then dedup."""
    declarations = {}
    for target, deps in edges:
        if target in deps:
            return "REFUSED_INVALID_GRAPH", []
        ordered = sorted(deps)
        if target in declarations and declarations[target] != ordered:
            return "REFUSED_CONFLICTING", []
        declarations[target] = ordered
    if detect_cycle(edges):
        return "REFUSED_INVALID_GRAPH", []
    normalized = [
        {"target": target, "dependencies": sorted(set(deps))}
        for target, deps in sorted(declarations.items())
    ]
    return "NORMALIZED", normalized


def build_cases():
    cases = []

    # A — normalization cases.
    normalize_inputs = [
        ("NORM-01", "G2 exact duplicate",
         [("t-root", ["d-a", "d-a", "d-b"]), ("d-a", []), ("d-b", [])]),
        ("NORM-02", "permutation of NORM-01",
         [("d-b", []), ("d-a", []), ("t-root", ["d-b", "d-a", "d-a"])]),
        ("NORM-03", "empty graph", []),
        ("NORM-04", "conflicting same-target declarations",
         [("t-root", ["d-a"]), ("t-root", ["d-b"]), ("d-a", []), ("d-b", [])]),
        ("NORM-05", "self dependency",
         [("t-root", ["t-root"])]),
        ("NORM-06", "two-node cycle",
         [("t-a", ["t-b"]), ("t-b", ["t-a"])]),
        ("NORM-07", "distinct compatible edges",
         [("t-root", ["d-a", "d-b"]), ("d-a", []), ("d-b", [])]),
        ("NORM-08", "multiplicity augmentation (E + identical(E))",
         [("t-root", ["d-a", "d-a", "d-b"]), ("d-a", []), ("d-b", []),
          ("t-root", ["d-a", "d-a", "d-b"]), ("d-a", []), ("d-b", [])]),
    ]
    for case_id, title, edges in normalize_inputs:
        verdict, expected_edges = normalize(edges)
        cases.append({
            "case_id": case_id,
            "case_type": "normalize",
            "experiment": "A",
            "title": title,
            "edges": [{"target": t, "dependencies": d} for t, d in edges],
            "expected_verdict": verdict,
            "expected_edges": expected_edges,
            "provenance": provenance(
                "independent NORMALIZE reference with conflict-before-dedup",
                "STRUCTURAL_INVARIANT_VERIFIED",
            ),
        })

    # B — digest propagation relations (no hex golden: relation tokens only).
    expected_relations = [
        ("DIG-GA-LOCK", "G-A", "ACTUAL_LOCK_GRAPH_DIGEST", "BASELINE"),
        ("DIG-GB-LOCK", "G-B", "ACTUAL_LOCK_GRAPH_DIGEST", "EDGE_MATERIAL_EQUAL"),
        ("DIG-GB-PLAN", "G-B", "ACTUAL_PLAN_CORE_DIGEST", "DIFFERENT"),
        ("DIG-GC-LOCK", "G-C", "ACTUAL_LOCK_GRAPH_DIGEST", "DIFFERENT"),
        ("DIG-GC-PLAN", "G-C", "ACTUAL_PLAN_CORE_DIGEST", "DIFFERENT"),
    ]
    for case_id, fixture, evidence_class, relation in expected_relations:
        cases.append({
            "case_id": case_id,
            "case_type": "digest-relation",
            "experiment": "B",
            "fixture": fixture,
            "evidence_class": evidence_class,
            "expected_relation": relation,
            "provenance": provenance(
                "relation expectations; real hex asserted in af-compiler tests",
                "INTERNAL_RELATION_VERIFIED",
            ),
        })

    # C — version compatibility (independently specified expected verdicts).
    version_cases = [
        ("VER-ALLOWED", {"families": [1], "envelopes": [1],
                          "payloads": {"TaskAttemptStarted": [1]},
                          "family_envelope": {"1": [1]}, "upcasters": []},
         {"spec_family_version": 1, "envelope_schema_version": 1,
          "payload_type": "TaskAttemptStarted", "payload_schema_version": 1},
         "KNOWN_SCHEMA"),
        ("VER-CONFLICT", {"families": [1], "envelopes": [1, 2],
                          "payloads": {"TaskAttemptStarted": [1]},
                          "family_envelope": {"1": [1]}, "upcasters": []},
         {"spec_family_version": 1, "envelope_schema_version": 2,
          "payload_type": "TaskAttemptStarted", "payload_schema_version": 1},
         "CONFLICT"),
        ("VER-MISSING", {"families": [1], "envelopes": [1],
                         "payloads": {}, "family_envelope": {"1": [1]},
                         "upcasters": []},
         {"spec_family_version": 1, "envelope_schema_version": 1,
          "payload_type": "UnknownEvent", "payload_schema_version": 1},
         "MISSING_SCHEMA"),
        ("VER-UNSUPPORTED", {"families": [1], "envelopes": [1],
                             "payloads": {"TaskAttemptStarted": [1]},
                             "family_envelope": {"1": [1]}, "upcasters": []},
         {"spec_family_version": 1, "envelope_schema_version": 1,
          "payload_type": "TaskAttemptStarted", "payload_schema_version": 9},
         "UNSUPPORTED_VERSION"),
        ("VER-UPCAST", {"families": [1], "envelopes": [1],
                        "payloads": {"LegacyEvent": [2]},
                        "family_envelope": {"1": [1]},
                        "upcasters": [["LegacyEvent", 1]]},
         {"spec_family_version": 1, "envelope_schema_version": 1,
          "payload_type": "LegacyEvent", "payload_schema_version": 1},
         "UPCAST_REQUIRED"),
        ("VER-BAD-FAMILY", {"families": [1], "envelopes": [1],
                            "payloads": {"TaskAttemptStarted": [1]},
                            "family_envelope": {"1": [1]}, "upcasters": []},
         {"spec_family_version": 7, "envelope_schema_version": 1,
          "payload_type": "TaskAttemptStarted", "payload_schema_version": 1},
         "UNSUPPORTED_VERSION"),
    ]
    for case_id, registry, query, expected in version_cases:
        cases.append({
            "case_id": case_id,
            "case_type": "version",
            "experiment": "C",
            "registry": registry,
            "query": query,
            "expected_verdict": expected,
            "provenance": provenance(
                "independent compatibility matrix expectation",
                "STRUCTURAL_INVARIANT_VERIFIED",
            ),
        })

    # D — replay R1-R10 scenario table.
    replay_rows = [
        ("R1", "REPLAY_PROCEED"), ("R2", "HARD_FAIL"), ("R3", "REJECT_CONFLICT"),
        ("R4", "REJECT_UNSUPPORTED_FAMILY"), ("R5", "UPCAST_REQUIRED"),
        ("R6", "HARD_FAIL"), ("R7", "CHECKPOINT_REJECTED_FALLBACK"),
        ("R8", "HARD_FAIL"), ("R9", "REPLAY_PROCEED"),
        ("R10", "DRAFT_TOKEN_REJECTED"),
    ]
    for scenario, verdict in replay_rows:
        cases.append({
            "case_id": f"REPLAY-{scenario}",
            "case_type": "replay",
            "experiment": "D",
            "scenario": scenario,
            "expected_verdict": verdict,
            "provenance": provenance(
                "versioned replay decision table",
                "STRUCTURAL_INVARIANT_VERIFIED",
            ),
        })

    # E — EventKey / DeliveryId boundary.
    eventkey_cases = [
        ("KEY-01", ["run_id", "execution_epoch", "logical_occurrence_binding",
                    "producer_identity", "semantic_uniqueness_slot",
                    "event_specific_correlation"], ""),
        ("KEY-02", ["run_id", "delivery_id"], "ACV-013"),
        ("KEY-03", ["run_id", "region"], "ACV-013"),
        ("KEY-04", ["run_id", "transport_attempt"], "ACV-013"),
        ("KEY-05", ["run_id", "dispatcher"], "ACV-013"),
        ("KEY-06", ["run_id", "received_at"], "ACV-013"),
        ("KEY-07", ["run_id", "routing_metadata"], "ACV-013"),
    ]
    for case_id, fields, expected_code in eventkey_cases:
        cases.append({
            "case_id": case_id,
            "case_type": "eventkey",
            "experiment": "E",
            "event_key_fields": fields,
            "expected_code": expected_code,
            "provenance": provenance(
                "physical delivery metadata never enters logical identity",
                "STRUCTURAL_INVARIANT_VERIFIED",
            ),
        })

    # F — candidate / committed authority.
    authority_cases = [
        ("AUTH-01", ["event_id"], None, "SCV-007"),
        ("AUTH-02", ["journal_seq"], None, "SCV-007"),
        ("AUTH-03", ["payload_digest"], None, "SCV-007"),
        ("AUTH-04", ["journal_writer_fence"], None, "SCV-007"),
        ("AUTH-05", ["surprise_durable_field"], None, "SCV-017"),
        ("AUTH-06", ["event_key"], "NoSuchEvent", "SCV-017"),
        ("AUTH-07", ["event_key", "run_id"], None, ""),
    ]
    for case_id, fields, variant, expected_code in authority_cases:
        cases.append({
            "case_id": case_id,
            "case_type": "authority",
            "experiment": "F",
            "declared_fields": fields,
            "attempted_variant": variant,
            "expected_code": expected_code,
            "provenance": provenance(
                "candidate authority boundary vectors",
                "STRUCTURAL_INVARIANT_VERIFIED",
            ),
        })

    return cases


def main():
    cases = build_cases()
    bundle = {
        "schema": "agentflow.internal.contract-alignment-oracle/1-draft",
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "generator_implementation": GENERATOR,
        "generator_dependencies": "python3-stdlib-only",
        "case_count": len(cases),
        "cases": cases,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(
        json.dumps(bundle, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"wrote {OUT.relative_to(ROOT)} with {len(cases)} cases")


if __name__ == "__main__":
    main()
