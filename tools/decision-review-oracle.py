#!/usr/bin/env python3
"""Independent decision-review counterexample oracle for P14.

This script is an INDEPENDENT generator of the expected invariants and bytes
used by the P14 adjudication layer. It never imports, invokes or reads the
Rust implementation; the Rust side only CONSUMES the generated expectations
and recomputes them with its own functions (`dedupe_verdict`,
`identity_slot_guard`, `concat_collision_demo`,
`duplicate_edge_policy_outcomes`, `af_core::hash_v1`,
`encode_experimental`) for comparison.

Scope and status (P14 task §9):
  * outputs live under docs/implementation/drafts (unregistered draft area),
    never under spec/conformance, and are marked NOT_GOLDEN_FROZEN;
  * Python standard library only (json/hashlib/unicodedata/base64);
  * every case carries full provenance with freeze_eligibility=BLOCKED;
  * regenerating this file's output changes no frozen corpus.

Run from the repository root:
    python tools/decision-review-oracle.py
"""

import base64
import hashlib
import json
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-decision-review/decision-counterexamples.draft.json"
)

DRAFT_VERSION = "experimental-draft/1"
ACE1_SOURCE = "spec/encoding/ace1-grammar.md"
SHAPE_SOURCE = "P13 runtime_preflight ExperimentalDraftShape"
GENERATOR = "tools/decision-review-oracle.py"


def provenance(note):
    return {
        "input": "independently authored P14 counterexample vector",
        "draft_shape_version": DRAFT_VERSION,
        "normative_ace1_source": ACE1_SOURCE,
        "candidate_shape_source": SHAPE_SOURCE,
        "generator_implementation": GENERATOR,
        "generator_version": "python-stdlib/1",
        "reviewer_status": "INDEPENDENT_DRAFT",
        "freeze_eligibility": "BLOCKED",
        "note": note,
    }


# --- Independent ACE1 primitive encoder (same frozen rules, separate code) --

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


def canonical_integer(text):
    if not text:
        raise ValueError("empty integer text")
    neg = text.startswith("-")
    digits = text[1:] if neg else text
    if not digits or not all(c in "0123456789" for c in digits):
        raise ValueError(f"non-canonical integer {text!r}")
    if len(digits) > 1 and digits.startswith("0"):
        raise ValueError(f"leading zero in {text!r}")
    if neg and digits == "0":
        raise ValueError("negative zero rejected")
    return text


RANGES = {
    "int32": (-(2**31), 2**31 - 1),
    "uint32": (0, 2**32 - 1),
    "int64": (-(2**63), 2**63 - 1),
    "uint64": (0, 2**64 - 1),
}


def encode_primitive(shape_token, value):
    if shape_token == "bool":
        if not isinstance(value, bool):
            raise ValueError("bool expected")
        return "true" if value else "false"
    if shape_token == "string":
        if not isinstance(value, str):
            raise ValueError("string expected")
        return escape_string(unicodedata.normalize("NFC", value))
    if shape_token == "bytes":
        if not isinstance(value, str):
            raise ValueError("bytes expect unpadded base64url text")
        raw = base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))
        if base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=") != value:
            raise ValueError("bytes input is not canonical unpadded base64url")
        return escape_string(value)
    if shape_token in RANGES:
        if not isinstance(value, str):
            raise ValueError(f"{shape_token} canonical text must be a JSON string")
        text = canonical_integer(value)
        number = int(text)
        low, high = RANGES[shape_token]
        if not low <= number <= high:
            raise ValueError(f"{shape_token} out of range: {number}")
        return escape_string(text)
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


# --- Independent rule implementations (not copied from the Rust sources) ----

def dedupe_verdict(same_key, material_equal):
    if same_key and material_equal:
        return "DUPLICATE"
    if same_key and not material_equal:
        return "CONFLICT"
    return "INDEPENDENTLY_EVALUATED"


def naive_concat(left, right):
    return left + right


def tagged_material(tag, material):
    return (
        len(tag).to_bytes(8, "big")
        + tag
        + len(material).to_bytes(8, "big")
        + material
    )


def edge_policy_counts():
    preserved = ["dep-a", "dep-a", "dep-b"]
    normalized = sorted(set(preserved))
    return len(normalized), len(preserved)


def hash_v1(domain, payload):
    return hashlib.sha256(b"AF\x00" + domain.encode("utf-8") + b"\x00" + payload).hexdigest()


def ace1_case(case_id, description, fields, note):
    shape = {
        "shape_id": case_id,
        "version": DRAFT_VERSION,
        "fields": fields,
    }
    return {
        "case_id": case_id,
        "case_type": "ace1",
        "description": description,
        "shape": shape,
        "expected_ace1_utf8": encode_record(shape),
        "expected_error": None,
        "provenance": provenance(note),
    }


def ace1_negative_case(case_id, description, shape, expected_error, note):
    try:
        encode_record(shape)
    except ValueError as error:
        if expected_error not in str(error):
            raise AssertionError(
                f"{case_id}: expected {expected_error!r}, got {error!s}"
            )
    else:
        raise AssertionError(f"{case_id}: expected failure but encoding succeeded")
    return {
        "case_id": case_id,
        "case_type": "ace1",
        "description": description,
        "shape": shape,
        "expected_ace1_utf8": None,
        "expected_error": expected_error,
        "provenance": provenance(note),
    }


def build_cases():
    cases = []

    # CE-10 semantic field mutation: base vs mutant must produce distinct
    # canonical bytes (independently encoded here).
    cases.append(
        ace1_case(
            "DR-MUT-01",
            "base semantic record; independently encoded ACE1 expected bytes",
            [
                {"name": "attempt", "shape_token": "uint32", "value": "3"},
                {"name": "outcome", "shape_token": "string", "value": "started"},
            ],
            "base vector for mutation detection",
        )
    )
    cases.append(
        ace1_case(
            "DR-MUT-02",
            "mutant: one determined semantic field changes; bytes must differ",
            [
                {"name": "attempt", "shape_token": "uint32", "value": "4"},
                {"name": "outcome", "shape_token": "string", "value": "started"},
            ],
            "mutant vector; distinct expected bytes asserted on the Rust side",
        )
    )

    # CE-05 dedupe relationships (task §7.2 three required relations).
    for case_id, same_key, material_equal in [
        ("DR-DEDUP-01", True, True),
        ("DR-DEDUP-02", True, False),
        ("DR-DEDUP-03", False, True),
    ]:
        expected = dedupe_verdict(same_key, material_equal)
        cases.append({
            "case_id": case_id,
            "case_type": "dedupe",
            "description": f"same_key={same_key} material_equal={material_equal}",
            "inputs": {
                "same_key": same_key,
                "material_equal": material_equal,
            },
            "expected_verdict": expected,
            "provenance": provenance("independent three-rule dedupe verdict"),
        })

    # CE-06 concat collision vs length-prefixed tagged material.
    cases.append({
        "case_id": "DR-CONF-01",
        "case_type": "concat",
        "description": "naive concat of (ab,c) and (a,bc) collides",
        "inputs": {
            "pair_one": ["ab", "c"],
            "pair_two": ["a", "bc"],
        },
        "expected_verdict": (
            "CONCAT_COLLISION"
            if naive_concat(b"ab", b"c") == naive_concat(b"a", b"bc")
            else "NO_COLLISION"
        ),
        "provenance": provenance("string concatenation is not an unambiguous boundary"),
    })
    cases.append({
        "case_id": "DR-CONF-02",
        "case_type": "concat",
        "description": "length-prefixed tagged material keeps the same pairs distinct",
        "inputs": {
            "pair_one": ["ab", "c"],
            "pair_two": ["a", "bc"],
        },
        "expected_verdict": (
            "TAGGED_DISTINCT"
            if tagged_material(b"ab", b"c") != tagged_material(b"a", b"bc")
            else "TAGGED_COLLISION"
        ),
        "provenance": provenance("u64 BE length prefix removes the collision class"),
    })

    # CE-04 identity slot mixing.
    cases.append({
        "case_id": "DR-ID-01",
        "case_type": "identity",
        "description": "EventKey material presented in the EventId slot is rejected",
        "inputs": {"claimed": "EVENT_ID", "actual": "EVENT_KEY"},
        "expected_error": "ADV-008",
        "provenance": provenance("identity slot confusion counterexample"),
    })
    cases.append({
        "case_id": "DR-ID-02",
        "case_type": "identity",
        "description": "matching claimed/actual slots are accepted",
        "inputs": {"claimed": "EVENT_KEY", "actual": "EVENT_KEY"},
        "expected_error": None,
        "provenance": provenance("positive identity-slot guard vector"),
    })

    # CE-02 duplicate edge policy.
    normalized_count, preserved_count = edge_policy_counts()
    cases.append({
        "case_id": "DR-EDGE-01",
        "case_type": "edge",
        "description": "reject/normalize/preserve are observably distinct on one duplicate edge",
        "inputs": {"dependency_list": ["dep-a", "dep-a", "dep-b"]},
        "expected_normalized_count": normalized_count,
        "expected_preserved_count": preserved_count,
        "expected_observably_distinct": normalized_count != preserved_count,
        "provenance": provenance("duplicate-edge policy outcomes computed independently"),
    })

    # CE-07 unknown payload version.
    cases.append(
        ace1_negative_case(
            "DR-VER-01",
            "unknown payload schema version is rejected before encoding",
            {
                "shape_id": "DR-VER-01",
                "version": "experimental-draft/9",
                "fields": [{"name": "v", "shape_token": "uint32", "value": "1"}],
            },
            "DRAFT_VERSION_MISMATCH",
            "unknown version fail-closed (EPV-005 class)",
        )
    )

    # CE-08 unsupported variant/type.
    cases.append(
        ace1_negative_case(
            "DR-VAR-01",
            "composite unsupported variant token cannot be encoded",
            {
                "shape_id": "DR-VAR-01",
                "version": DRAFT_VERSION,
                "fields": [
                    {"name": "event", "shape_token": "TaskAttemptStarted", "value": "x"}
                ],
            },
            "non-primitive/unknown shape token",
            "unsupported variant fail-closed (EPV-003 class)",
        )
    )

    # Prefix-separation HashV1 probe (CE-06 domain side).
    domain = "journal-event-payload"
    payload = b"p14-dedupe-prefix-probe"
    prefix_a = b"dedupe-v1\x00"
    prefix_b = b"payload-v1\x00"
    material_a = prefix_a + payload
    material_b = prefix_b + payload
    probe = {
        "domain": domain,
        "payload_hex": payload.hex(),
        "prefix_a_hex": prefix_a.hex(),
        "prefix_b_hex": prefix_b.hex(),
        "expected": {
            "a": hash_v1(domain, material_a),
            "b": hash_v1(domain, material_b),
        },
        "note": "independent hashlib evidence; same domain, different prefixed material",
    }
    if probe["expected"]["a"] == probe["expected"]["b"]:
        raise AssertionError("prefix separation probe failed")

    return cases, probe


def main():
    cases, probe = build_cases()
    bundle = {
        "schema": "agentflow.internal.decision-review-oracle/1-draft",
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
        "hashv1_prefix_probe": probe,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(
        json.dumps(bundle, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"wrote {OUT.relative_to(ROOT)} with {len(cases)} cases")


if __name__ == "__main__":
    main()
