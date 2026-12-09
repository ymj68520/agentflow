#!/usr/bin/env python3
"""Independent schema-closure oracle for P15 (experiments A-E).

Independent generator of expected invariants and bytes for the P15 schema
closure layer. It never imports, invokes or reads the Rust implementation;
the Rust side only CONSUMES the generated expectations and recomputes them
with its own functions for comparison.

Experiments:
  A  PlanCore candidate field material (ACE1 primitive subshape + mutation)
  B  LockGraph duplicate-edge policy simulator (three policies, framed SHA256)
  C  Candidate vs committed envelope authority (negative code vectors)
  D  Version scope and unknown-version resolution
  E  Structured EventKey / dedupe identity

Scope and status (P15 task §11):
  * outputs live under docs/implementation/drafts (unregistered draft area),
    never under spec/conformance, and are marked NOT_GOLDEN_FROZEN;
  * Python standard library only (json/hashlib/unicodedata/base64);
  * every case carries full provenance with freeze_eligibility=BLOCKED;
  * regenerating this file's output changes no frozen corpus.

Run from the repository root:
    python tools/schema-closure-oracle.py
"""

import base64
import hashlib
import json
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-schema-closure/schema-closure-oracle.json"
)

DRAFT_VERSION = "experimental-draft/1"
ACE1_SOURCE = "spec/encoding/ace1-grammar.md"
GENERATOR = "tools/schema-closure-oracle.py"


def provenance(note, verdict_class):
    return {
        "input": "independently authored P15 schema-closure vector",
        "draft_shape_version": DRAFT_VERSION,
        "normative_ace1_source": ACE1_SOURCE,
        "generator_implementation": GENERATOR,
        "generator_version": "python-stdlib/1",
        "reviewer_status": "INDEPENDENT_DRAFT",
        "freeze_eligibility": "BLOCKED",
        "verdict_class": verdict_class,
        "note": note,
    }


# --- Independent ACE1 primitive encoder (frozen rules, separate code) -------

def escape_string(text):
    out = []
    for ch in text:
        o = ord(ch)
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\b":
            out.append("\\b")
        elif ch == "\t":
            out.append("\\t")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\f":
            out.append("\\f")
        elif ch == "\r":
            out.append("\\r")
        elif o < 0x20:
            out.append("\\u%04x" % o)
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def encode_primitive(shape_token, value):
    if shape_token == "bool":
        if not isinstance(value, bool):
            raise ValueError("bool expected")
        return "true" if value else "false"
    if shape_token == "string":
        if not isinstance(value, str):
            raise ValueError("string expected")
        return escape_string(unicodedata.normalize("NFC", value))
    if shape_token == "uint32":
        if not isinstance(value, str) or not value.isdigit() or (
            len(value) > 1 and value.startswith("0")
        ):
            raise ValueError(f"non-canonical uint32 {value!r}")
        number = int(value)
        if not 0 <= number <= 2**32 - 1:
            raise ValueError("uint32 out of range")
        return escape_string(value)
    if shape_token == "bytes":
        raw = base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))
        if base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=") != value:
            raise ValueError("bytes input is not canonical unpadded base64url")
        return escape_string(value)
    raise ValueError(f"non-primitive/unknown shape token {shape_token!r}")


def encode_record(shape):
    if shape["version"] != DRAFT_VERSION:
        raise ValueError("DRAFT_VERSION_MISMATCH")
    fields = shape["fields"]
    names = [field["name"] for field in fields]
    if len(names) != len(set(names)):
        raise ValueError("DUPLICATE_FIELD")
    ordered = sorted(
        fields,
        key=lambda field: unicodedata.normalize("NFC", field["name"]).encode("utf-8"),
    )
    members = []
    for field in ordered:
        member_value = encode_primitive(field["shape_token"], field["value"])
        members.append(
            escape_string(unicodedata.normalize("NFC", field["name"])) + ":" + member_value
        )
    return "{" + ",".join(members) + "}"


# --- Experiment B: independent duplicate-edge simulator ---------------------

def frame_string(out, value):
    raw = value.encode("utf-8")
    out.extend(len(raw).to_bytes(8, "big"))
    out.extend(raw)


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


def apply_policy(edges, policy):
    """edges: list of (target, [deps]); returns the simulator verdict dict."""
    targets = [target for target, _ in edges]
    if len(targets) != len(set(targets)):
        return {"verdict": "REJECTED_CONFLICTING_RECORDS", "identity_hex": "",
                "edge_count": 0, "dependency_counts": []}
    prepared = []
    for target, deps in edges:
        ordered = sorted(deps)
        if policy == "NORMALIZE":
            ordered = list(dict.fromkeys(ordered))
        if policy == "REJECT" and any(
            ordered[i] == ordered[i + 1] for i in range(len(ordered) - 1)
        ):
            return {"verdict": "REJECTED_DUPLICATE_EDGE", "identity_hex": "",
                    "edge_count": 0, "dependency_counts": []}
        prepared.append((target, ordered))
    prepared.sort(key=lambda edge: edge[0])
    if detect_cycle(prepared):
        return {"verdict": "REJECTED_CYCLE", "identity_hex": "",
                "edge_count": 0, "dependency_counts": []}
    material = bytearray(b"af-sim/lock-graph@1\x00")
    material += len(prepared).to_bytes(8, "big")
    counts = []
    for target, deps in prepared:
        frame_string(material, target)
        material += len(deps).to_bytes(8, "big")
        counts.append(len(deps))
        for dep in deps:
            frame_string(material, dep)
    return {
        "verdict": "MATERIALIZED",
        "identity_hex": hashlib.sha256(material).hexdigest(),
        "edge_count": len(prepared),
        "dependency_counts": counts,
    }


def plan_closure(edges):
    nodes = set()
    for target, deps in edges:
        nodes.add(target)
        nodes.update(deps)
    material = bytearray(b"af-sim/plan-closure@1\x00")
    material += len(nodes).to_bytes(8, "big")
    for node in sorted(nodes):
        frame_string(material, node)
    return {
        "verdict": "MATERIALIZED",
        "identity_hex": hashlib.sha256(material).hexdigest(),
        "edge_count": len(edges),
        "dependency_counts": [len(nodes)],
    }


FIXTURES = {
    "G1_EMPTY_GRAPH": [],
    "G2_EXACT_DUPLICATE": [
        ("t-root", ["d-a", "d-a", "d-b"]),
        ("d-a", []),
        ("d-b", []),
    ],
    "G3_SAME_TARGET_DIFFERENT_DIGEST": [
        ("t-root", ["d-a", "d-b"]),
        ("d-a", []),
        ("d-b", []),
    ],
    "G3_PRIME_ALTERNATIVE_DIGEST": [
        ("t-root", ["d-a", "d-c"]),
        ("d-a", []),
        ("d-c", []),
    ],
    "G5_REORDERED_SAME_SET": [
        ("d-b", []),
        ("d-a", []),
        ("t-root", ["d-b", "d-a", "d-a"]),
    ],
    "G6_SELF_DEPENDENCY": [("t-root", ["t-root"])],
    "G7_TWO_NODE_CYCLE": [("t-a", ["t-b"]), ("t-b", ["t-a"])],
}
CONFLICTING_RECORD_FIXTURE = [
    ("t-root", ["d-a"]),
    ("t-root", ["d-b"]),
    ("d-a", []),
    ("d-b", []),
]


# --- Experiment D: independent version resolution ---------------------------

def resolve_version(registry, query):
    if (
        query["spec_family_version"] not in registry["families"]
        or query["envelope_schema_version"] not in registry["envelopes"]
    ):
        return "UNSUPPORTED_VERSION"
    allowed = registry["family_envelope"].get(str(query["spec_family_version"]), [])
    if allowed and query["envelope_schema_version"] not in allowed:
        return "CONFLICT"
    versions = registry["payloads"].get(query["payload_type"])
    if versions is None:
        return "MISSING_SCHEMA"
    if query["payload_schema_version"] in versions:
        return "KNOWN_SCHEMA"
    key = [query["payload_type"], query["payload_schema_version"]]
    if key in registry.get("upcasters", []):
        return "UPCAST_REQUIRED"
    return "UNSUPPORTED_VERSION"


# --- Experiment E: independent dedupe and takeover rules --------------------

def dedupe_verdict(same_key, material_equal):
    if same_key and material_equal:
        return "DUPLICATE"
    if same_key and not material_equal:
        return "CONFLICT"
    return "INDEPENDENTLY_EVALUATED"


def build_cases():
    cases = []

    # Experiment A: PlanCore primitive subshape + mutation pair.
    base_shape = {
        "shape_id": "PLAN-A-BASE",
        "version": DRAFT_VERSION,
        "fields": [
            {"name": "canonical_record_version", "shape_token": "uint32", "value": "1"},
            {"name": "compiler_semantics_version", "shape_token": "string",
             "value": "agentflow.compiler-semantics@1"},
        ],
    }
    mutant_shape = {
        "shape_id": "PLAN-A-MUTANT",
        "version": DRAFT_VERSION,
        "fields": [
            {"name": "canonical_record_version", "shape_token": "uint32", "value": "2"},
            {"name": "compiler_semantics_version", "shape_token": "string",
             "value": "agentflow.compiler-semantics@1"},
        ],
    }
    cases.append({
        "case_id": "PLAN-A-BASE",
        "case_type": "ace1",
        "experiment": "A",
        "shape": base_shape,
        "expected_ace1_utf8": encode_record(base_shape),
        "expected_error": None,
        "provenance": provenance(
            "primitive-only PlanCore subshape; full record stays NOT_EXECUTABLE_MISSING_SCHEMA",
            "EXPERIMENTAL_DRAFT_VERIFIED",
        ),
    })
    cases.append({
        "case_id": "PLAN-A-MUTANT",
        "case_type": "ace1",
        "experiment": "A",
        "shape": mutant_shape,
        "expected_ace1_utf8": encode_record(mutant_shape),
        "expected_error": None,
        "provenance": provenance(
            "semantic version mutation must change canonical bytes",
            "EXPERIMENTAL_DRAFT_VERIFIED",
        ),
    })
    cases.append({
        "case_id": "PLAN-A-BAD-DOMAIN",
        "case_type": "ace1",
        "experiment": "A",
        "shape": {
            "shape_id": "PLAN-A-BAD-DOMAIN",
            "version": DRAFT_VERSION,
            "fields": [
                {"name": "lock_graph_digest", "shape_token": "DigestRef", "value": "x"}
            ],
        },
        "expected_ace1_utf8": None,
        "expected_error": "non-primitive/unknown shape token",
        "provenance": provenance(
            "composite digest-ref blocks exact bytes",
            "NOT_EXECUTABLE_MISSING_SCHEMA",
        ),
    })

    # Experiment B: duplicate-edge policies over every fixture.
    for label, edges in FIXTURES.items():
        for policy in ("REJECT", "NORMALIZE", "PRESERVE"):
            cases.append({
                "case_id": f"EDGE-{label}-{policy}",
                "case_type": "duplicate-edge",
                "experiment": "B",
                "fixture": label,
                "edges": [{"target": t, "dependencies": d} for t, d in edges],
                "policy": policy,
                "expected": apply_policy(edges, policy),
                "expected_plan_closure": plan_closure(edges),
                "provenance": provenance(
                    "independently framed simulator identity; not a HashV1 domain digest",
                    "STRUCTURAL_INVARIANT_VERIFIED",
                ),
            })
    for policy in ("REJECT", "NORMALIZE", "PRESERVE"):
        cases.append({
            "case_id": f"EDGE-CONFLICT-{policy}",
            "case_type": "duplicate-edge",
            "experiment": "B",
            "fixture": "CONFLICTING_RECORDS",
            "edges": [
                {"target": t, "dependencies": d} for t, d in CONFLICTING_RECORD_FIXTURE
            ],
            "policy": policy,
            "expected": apply_policy(CONFLICTING_RECORD_FIXTURE, policy),
            "expected_plan_closure": plan_closure(CONFLICTING_RECORD_FIXTURE),
            "provenance": provenance("duplicate target declarations conflict",
                                     "STRUCTURAL_INVARIANT_VERIFIED"),
        })

    # Experiment C: envelope authority negative vectors.
    envelope_cases = [
        ("ENV-NEG-01", ["journal_seq"], None, None, "SCV-007"),
        ("ENV-NEG-02", ["event_id"], None, None, "SCV-007"),
        ("ENV-NEG-03", ["committed_at"], None, None, "SCV-007"),
        ("ENV-NEG-04", ["logical_time"], None, None, "SCV-007"),
        ("ENV-NEG-05", ["journal_writer_fence"], None, None, "SCV-007"),
        ("ENV-NEG-07", ["surprise_durable_field"], None, None, "SCV-017"),
        ("ENV-NEG-08", ["event_key"], "NoSuchEvent", None, "SCV-017"),
    ]
    for case_id, fields, variant, _, expected_code in envelope_cases:
        cases.append({
            "case_id": case_id,
            "case_type": "envelope",
            "experiment": "C",
            "declared_fields": fields,
            "attempted_variant": variant,
            "expected_code": expected_code,
            "provenance": provenance("candidate authority boundary vector",
                                     "STRUCTURAL_INVARIANT_VERIFIED"),
        })
    cases.append({
        "case_id": "ENV-NEG-06",
        "case_type": "run-epoch",
        "experiment": "C",
        "candidate": {"run_id": "run-9", "epoch": 7},
        "store": {"run_id": "run-9", "epoch": 6},
        "expected_code": "SCV-017",
        "provenance": provenance("wrong epoch binding rejected",
                                 "STRUCTURAL_INVARIANT_VERIFIED"),
    })
    cases.append({
        "case_id": "ENV-NEG-09",
        "case_type": "committed-envelope",
        "experiment": "C",
        "present_fields": ["event_id", "event_key"],
        "digest_matches": True,
        "expected_code": "SCV-015",
        "provenance": provenance("incomplete committed envelope",
                                 "STRUCTURAL_INVARIANT_VERIFIED"),
    })
    cases.append({
        "case_id": "ENV-NEG-10",
        "case_type": "committed-envelope",
        "experiment": "C",
        "present_fields": "ALL_FIFTEEN",
        "digest_matches": False,
        "expected_code": "SCV-016",
        "provenance": provenance("payload digest mismatch",
                                 "STRUCTURAL_INVARIANT_VERIFIED"),
    })

    # Experiment D: version resolution.
    registry = {
        "families": [1],
        "envelopes": [1, 2],
        "payloads": {"TaskAttemptStarted": [1, 2], "LegacyEvent": [2]},
        "family_envelope": {"1": [1]},
        "upcasters": [["LegacyEvent", 1]],
    }
    version_queries = [
        ("VER-KNOWN", {"spec_family_version": 1, "envelope_schema_version": 1,
                       "payload_type": "TaskAttemptStarted", "payload_schema_version": 2},
         "KNOWN_SCHEMA"),
        ("VER-UNSUPPORTED", {"spec_family_version": 1, "envelope_schema_version": 1,
                             "payload_type": "TaskAttemptStarted", "payload_schema_version": 9},
         "UNSUPPORTED_VERSION"),
        ("VER-MISSING", {"spec_family_version": 1, "envelope_schema_version": 1,
                         "payload_type": "UnknownEvent", "payload_schema_version": 1},
         "MISSING_SCHEMA"),
        ("VER-CONFLICT", {"spec_family_version": 1, "envelope_schema_version": 2,
                          "payload_type": "TaskAttemptStarted", "payload_schema_version": 1},
         "CONFLICT"),
        ("VER-UPCAST", {"spec_family_version": 1, "envelope_schema_version": 1,
                        "payload_type": "LegacyEvent", "payload_schema_version": 1},
         "UPCAST_REQUIRED"),
        ("VER-BAD-FAMILY", {"spec_family_version": 7, "envelope_schema_version": 1,
                            "payload_type": "TaskAttemptStarted", "payload_schema_version": 1},
         "UNSUPPORTED_VERSION"),
    ]
    for case_id, query, expected in version_queries:
        actual = resolve_version(registry, query)
        assert actual == expected, f"{case_id}: {actual} != {expected}"
        cases.append({
            "case_id": case_id,
            "case_type": "version",
            "experiment": "D",
            "registry": registry,
            "query": query,
            "expected_verdict": expected,
            "provenance": provenance("independent resolution reference",
                                     "STRUCTURAL_INVARIANT_VERIFIED"),
        })
    for token, allowed in [("0-draft", False), ("1-draft", False), ("@1", True), ("@2", True)]:
        cases.append({
            "case_id": f"VER-TOKEN-{token}",
            "case_type": "version-token",
            "experiment": "D",
            "token": token,
            "expected_formal_allowed": allowed,
            "expected_code": None if allowed else "SCV-010",
            "provenance": provenance("draft tokens never promote to formal versions",
                                     "STRUCTURAL_INVARIANT_VERIFIED"),
        })
    cases.append({
        "case_id": "VER-RECOVERY-CHECKPOINT",
        "case_type": "recovery",
        "experiment": "D",
        "artifact": "CHECKPOINT",
        "version_known": False,
        "expected_verdict": "CHECKPOINT_REJECTED_FALLBACK",
        "provenance": provenance("checkpoint fallback differs from journal hard fail",
                                 "STRUCTURAL_INVARIANT_VERIFIED"),
    })
    cases.append({
        "case_id": "VER-RECOVERY-JOURNAL",
        "case_type": "recovery",
        "experiment": "D",
        "artifact": "JOURNAL_EVENT",
        "version_known": False,
        "expected_verdict": "JOURNAL_UNKNOWN_HARD_FAIL",
        "provenance": provenance("unknown journal event has no fallback path",
                                 "STRUCTURAL_INVARIANT_VERIFIED"),
    })

    # Experiment E: EventKey / dedupe.
    dedupe_cases = [
        ("KEY-DEDUP-DUPLICATE", True, True, "DUPLICATE"),
        ("KEY-DEDUP-CONFLICT", True, False, "CONFLICT"),
        ("KEY-DEDUP-INDEPENDENT", False, True, "INDEPENDENTLY_EVALUATED"),
    ]
    for case_id, same_key, material_equal, expected in dedupe_cases:
        actual = dedupe_verdict(same_key, material_equal)
        assert actual == expected
        cases.append({
            "case_id": case_id,
            "case_type": "eventkey",
            "experiment": "E",
            "inputs": {"same_key": same_key, "material_equal": material_equal},
            "expected_verdict": expected,
            "provenance": provenance("dedupe relationship reference",
                                     "STRUCTURAL_INVARIANT_VERIFIED"),
        })
    cases.append({
        "case_id": "KEY-TAKEOVER-INVARIANT",
        "case_type": "takeover",
        "experiment": "E",
        "key_before": "run-7/epoch-2/occ-3",
        "key_after_same_fact": "run-7/epoch-2/occ-3",
        "expected_invariant_holds": True,
        "nd06_dependency_satisfied": False,
        "provenance": provenance(
            "owner takeover does not change the EventKey; ND-03 dependency still open",
            "GOLDEN_INELIGIBLE",
        ),
    })

    return cases


def main():
    cases = build_cases()
    bundle = {
        "schema": "agentflow.internal.schema-closure-oracle/1-draft",
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "draft_shape_version": DRAFT_VERSION,
        "normative_ace1_source": ACE1_SOURCE,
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
