#!/usr/bin/env python3
"""Independent draft canonical-encoding oracle for P13.

This script is an INDEPENDENT implementation of the experimental draft
encoding rules (ACE1 primitives applied to explicitly declared draft
shapes). It never imports, invokes or reads the Rust encoder; the Rust
side only CONSUMES the generated expected bytes and recomputes them with
`af_core::encode` for comparison.

Scope and status (P13 task §6/§7):
  * outputs live under docs/implementation/drafts (unregistered draft area),
    never under spec/conformance, and are marked NOT_GOLDEN_FROZEN;
  * only ACE1-primitive record shapes are encoded; composite business
    payloads remain DRAFT_ENCODING_BLOCKED on the Rust side;
  * Python standard library only (json/hashlib/unicodedata/base64);
  * regenerating this file's output does not change any frozen corpus.

Run from the repository root:
    python tools/draft-canonical-oracle.py
"""

import base64
import json
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json"
)

DRAFT_VERSION = "experimental-draft/1"
ACE1_SOURCE = "spec/encoding/ace1-grammar.md"
SHAPE_SOURCE = "P13 runtime_preflight ExperimentalDraftShape"
GENERATOR = "tools/draft-canonical-oracle.py"


def nfc(text: str) -> str:
    return unicodedata.normalize("NFC", text)


def escape_string(text: str) -> str:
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


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def canonical_integer(text: str) -> str:
    """Independent canonical decimal text check (ACE1 §3)."""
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


# Independent numeric range checks (mirror the Rust primitive widths).
RANGES = {
    "int32": (-(2**31), 2**31 - 1),
    "uint32": (0, 2**32 - 1),
    "int64": (-(2**63), 2**63 - 1),
    "uint64": (0, 2**64 - 1),
}


def encode_primitive(shape_token: str, value):
    """Encodes one ACE1 primitive independently of the Rust implementation."""
    if shape_token == "bool":
        if not isinstance(value, bool):
            raise ValueError(f"bool expected, got {type(value).__name__}")
        return "true" if value else "false"
    if shape_token == "string":
        if not isinstance(value, str):
            raise ValueError("string expected")
        return escape_string(nfc(value))
    if shape_token == "bytes":
        if not isinstance(value, str):
            raise ValueError("bytes expect unpadded base64url text")
        raw = base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))
        if b64url(raw) != value:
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
    """Encodes an experimental draft record; record members are sorted by
    unsigned UTF-8 byte sequence of the NFC field name (ACE1 §8)."""
    if shape["version"] != DRAFT_VERSION:
        raise ValueError("DRAFT_VERSION_MISMATCH")
    fields = shape["fields"]
    names = [field["name"] for field in fields]
    if len(names) != len(set(names)):
        raise ValueError("DUPLICATE_FIELD")
    ordered = sorted(fields, key=lambda field: nfc(field["name"]).encode("utf-8"))
    members = []
    for field in ordered:
        member_value = encode_primitive(field["shape_token"], field["value"])
        members.append(escape_string(nfc(field["name"])) + ":" + member_value)
    return "{" + ",".join(members) + "}"


def positive_case(case_id, description, fields, expected_note=""):
    shape = {
        "shape_id": case_id,
        "version": DRAFT_VERSION,
        "fields": fields,
    }
    expected = encode_record(shape)
    return {
        "case_id": case_id,
        "description": description,
        "shape": shape,
        "expected_ace1_utf8": expected,
        "expected_error": None,
        "provenance": {
            "input": "declared experimental draft shape",
            "draft_shape_version": DRAFT_VERSION,
            "normative_ace1_source": ACE1_SOURCE,
            "candidate_shape_source": SHAPE_SOURCE,
            "generator_implementation": GENERATOR,
            "generator_version": "python-stdlib/1",
            "reviewer_status": "INDEPENDENT_DRAFT",
            "freeze_eligibility": "BLOCKED",
            "note": expected_note,
        },
    }


def negative_case(case_id, description, shape, expected_error):
    # Validate that the error is real before recording it.
    try:
        encode_record(shape)
    except ValueError as error:
        actual = str(error)
        if expected_error not in actual:
            raise AssertionError(
                f"{case_id}: expected {expected_error!r}, got {actual!r}"
            )
    else:
        raise AssertionError(f"{case_id}: expected failure but encoding succeeded")
    return {
        "case_id": case_id,
        "description": description,
        "shape": shape,
        "expected_ace1_utf8": None,
        "expected_error": expected_error,
        "provenance": {
            "input": "declared experimental draft shape",
            "draft_shape_version": DRAFT_VERSION,
            "normative_ace1_source": ACE1_SOURCE,
            "candidate_shape_source": SHAPE_SOURCE,
            "generator_implementation": GENERATOR,
            "generator_version": "python-stdlib/1",
            "reviewer_status": "INDEPENDENT_DRAFT",
            "freeze_eligibility": "BLOCKED",
            "note": "negative case; stable error class only",
        },
    }


def build_cases():
    cases = []

    # --- Mechanics: record ordering (ACE1 §8) ---------------------------
    cases.append(
        positive_case(
            "EXP-ORD-01",
            "fields declared out of order; canonical bytes sort by NFC key",
            [
                {"name": "zeta", "shape_token": "bool", "value": True},
                {"name": "alpha", "shape_token": "uint32", "value": "7"},
                {"name": "middle", "shape_token": "string", "value": "ok"},
            ],
        )
    )

    # --- UTF-8/NFC --------------------------------------------------------
    cases.append(
        positive_case(
            "EXP-NFC-01",
            "NFC normalization of a canonical string field",
            [
                # U+00E9 single codepoint vs e + combining acute are NFC-equivalent.
                {"name": "label", "shape_token": "string", "value": "caf\u00e9"},
                {"name": "id", "shape_token": "uint64", "value": "42"},
            ],
        )
    )

    # --- Numeric machine representation ---------------------------------
    cases.append(
        positive_case(
            "EXP-NUM-01",
            "machine numerics are canonical strings, never JSON numbers",
            [
                {"name": "attempt", "shape_token": "uint32", "value": "3"},
                {"name": "iteration", "shape_token": "uint64", "value": "18446744073709551615"},
                {"name": "delta", "shape_token": "int64", "value": "-9001"},
            ],
        )
    )

    # --- Missing vs null distinction is enforced by the typed Rust layer;
    # here we cover bytes/base64url and bool mechanics. -------------------
    cases.append(
        positive_case(
            "EXP-BYTES-01",
            "bytes field uses unpadded base64url text",
            [
                {"name": "digest", "shape_token": "bytes", "value": b64url(b"\x00\x01\xfe\xff")},
                {"name": "flag", "shape_token": "bool", "value": False},
            ],
        )
    )

    # --- Option tagging is a frozen ACE1 rule; represented here as a
    # string field carrying the canonical tagged form for cross-check. ----
    cases.append(
        positive_case(
            "EXP-OPT-01",
            "option some/none tagged-object text recorded for rule comparison",
            [
                {"name": "none_form", "shape_token": "string", "value": '{"none":null}'},
                {"name": "some_form", "shape_token": "string", "value": '{"some":"x"}'},
            ],
            "tagged object semantics validated in Rust; strings here freeze the text",
        )
    )

    # --- Digest domain separation (HashV1 formula, independent hashlib) --
    import hashlib

    def hash_v1(domain: str, payload: bytes) -> str:
        return hashlib.sha256(b"AF\x00" + domain.encode("utf-8") + b"\x00" + payload).hexdigest()

    payload = b"p13-experimental-probe"
    domains = {}
    for domain in ("plan-core", "lock-graph", "journal-event-payload"):
        domains[domain] = hash_v1(domain, payload)
    if len(set(domains.values())) != 3:
        raise AssertionError("domain separation failed")

    # --- Negative: version mismatch -------------------------------------
    cases.append(
        negative_case(
            "EXP-NEG-VERSION",
            "unknown draft schema version is rejected",
            {
                "shape_id": "EXP-NEG-VERSION",
                "version": "experimental-draft/9",
                "fields": [{"name": "a", "shape_token": "bool", "value": True}],
            },
            "DRAFT_VERSION_MISMATCH",
        )
    )

    # --- Negative: duplicate field --------------------------------------
    cases.append(
        negative_case(
            "EXP-NEG-DUP",
            "duplicate field names are rejected before encoding",
            {
                "shape_id": "EXP-NEG-DUP",
                "version": DRAFT_VERSION,
                "fields": [
                    {"name": "a", "shape_token": "bool", "value": True},
                    {"name": "a", "shape_token": "bool", "value": False},
                ],
            },
            "DUPLICATE_FIELD",
        )
    )

    # --- Negative: non-primitive shape token ----------------------------
    cases.append(
        negative_case(
            "EXP-NEG-SHAPE",
            "composite/unknown shape tokens cannot be experimentally encoded",
            {
                "shape_id": "EXP-NEG-SHAPE",
                "version": DRAFT_VERSION,
                "fields": [{"name": "occurrence", "shape_token": "ComputationOccurrence", "value": "x"}],
            },
            "non-primitive/unknown shape token",
        )
    )

    # --- Negative: bad canonical integer --------------------------------
    cases.append(
        negative_case(
            "EXP-NEG-INT",
            "leading-zero machine integer is rejected",
            {
                "shape_id": "EXP-NEG-INT",
                "version": DRAFT_VERSION,
                "fields": [{"name": "seq", "shape_token": "uint32", "value": "07"}],
            },
            "leading zero",
        )
    )

    return cases, domains, payload.hex()


def main():
    cases, domains, payload_hex = build_cases()
    bundle = {
        "schema": "agentflow.internal.draft-encoding-oracle/1-draft",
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
        "hashv1_domain_probe": {
            "payload_hex": payload_hex,
            "expected_sha256_hex": domains,
            "note": "independent hashlib evidence; domain separation check",
        },
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(bundle, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)} with {len(cases)} cases")


if __name__ == "__main__":
    main()
