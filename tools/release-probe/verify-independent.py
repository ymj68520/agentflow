#!/usr/bin/env python3
"""Per-probe independent verification of the denied release surface (P35 P0-5).

The legacy ``verify.sh`` only proves that the *whole* denied crate fails to
compile. P34 showed that a crate-wide failure can hide probes which emit no
diagnostic of their own (the former #121/#125 typeck-pollution case). This
driver compiles every numbered probe in isolation and requires each to:

  * fail compilation on its own (a probe that compiles alone is a FAIL);
  * emit at least one accepted visibility/type/private-construction error;
  * place that error's span inside the probe's own generated lines;
  * produce no environment/dependency/parser failure.

Stdlib only. The scratch crate lives under ``target/p35-probe-sandbox`` with a
shared target dir, so the af-audit-runtime dependency builds once and each
iteration only recompiles the tiny probe binary. Nothing in the repository
probe sources is modified by the normal run; ``--self-check`` additionally
neutralizes one probe and asserts this driver correctly judges it FAIL.
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
from dataclasses import asdict, dataclass, field
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
DENIED_SRC = REPO / "tools/release-probe/denied/src/main.rs"
ALLOWED_DIR = REPO / "tools/release-probe/allowed"
SANDBOX = REPO / "target/p35-probe-sandbox/isolated"
SCRATCH_SRC = SANDBOX / "src/main.rs"
REPORT = REPO / "docs/implementation/evidence/p35-logs/release-probe-independent.json"
# Evidence-epoch publication grows the denied surface from the P46 276 probes
# by 12 (277..288). Reports are written with --report so frozen probe JSON is
# not rewritten.
EXPECTED_PROBES = 288

# Error natures accepted as genuine compile-time API rejection.
ACCEPTED_CODES = {
    "E0308",  # type mismatch
    "E0382",  # use after move
    "E0423",  # expected value, found struct/module
    "E0425",  # cannot find value/function (a removed/private symbol)
    "E0433",  # failed to resolve path (module present, item missing)
    "E0451",  # struct literal with private field
    "E0559",  # variant has no field
    "E0560",  # unknown struct field
    "E0596",  # cannot borrow as mutable
    "E0599",  # method/associated item not found
    "E0603",  # private module/function/constant
    "E0605",  # non-primitive cast
    "E0609",  # no field on type
    "E0616",  # private field access
    "E0624",  # private associated function
}
# Any of these means the failure is environmental, never valid probe evidence.
ENVIRONMENT_CODES = {
    "E0432",  # cannot find crate (dependency resolution)
    "E0463",  # can't find crate for target
    "E0514",  # metadata mismatch
    "E0554",  # unknown/unsupported feature
    "E0601",  # malformed generic (parser-level)
    "E0655",  # unstable library feature
    "E0670",  # malformed plugin
    "E0703",  # invalid ABI
}
PRIVATE_CONSTRUCTION = "cannot construct"
MARKER_RE = re.compile(r"^    // (\d+)\. ")
HOUSEKEEPING_RE = re.compile(r"^\s*let _ = [A-Za-z_][A-Za-z0-9_]*;\s*$")
CARGO_TOML = """[package]
name = "p35-isolated-probe"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
af-audit-runtime = { path = "../../../crates/af-audit-runtime" }
"""


@dataclass
class ProbeResult:
    probe_id: int
    target_symbol: str
    source_location: str
    expected_error_nature: str
    actual_error_code: str | None
    actual_error_span: str | None
    exit_code: int
    environment_errors: int
    independent_verdict: str
    detail: str = ""


@dataclass
class Probe:
    number: int
    marker: str
    body: list[str]


def split_probes(text: str) -> tuple[list[str], str, list[Probe]]:
    """Return (header lines, top-level helper source, numbered probes)."""
    lines = text.splitlines()
    main_start = next(i for i, line in enumerate(lines) if line.startswith("fn main()"))
    header = lines[:main_start]
    # Main body closes at its matching indentation-0 brace.
    main_close = next(i for i in range(main_start, len(lines)) if lines[i] == "}")
    body_lines = lines[main_start + 1 : main_close]
    helper = "\n".join(lines[main_close + 1 :]).strip()

    probes: list[Probe] = []
    current: Probe | None = None
    for line in body_lines:
        marker = MARKER_RE.match(line)
        if marker:
            if current is not None:
                probes.append(current)
            current = Probe(int(marker.group(1)), line.strip(), [])
        elif current is not None:
            current.body.append(line)
    if current is not None:
        probes.append(current)
    return header, helper, probes


def clean_body(probe: Probe) -> list[str]:
    """Drop dead-code suppression housekeeping that names absent nested fns."""
    return [line for line in probe.body if not HOUSEKEEPING_RE.match(line)]


def target_symbol(probe: Probe, body: list[str]) -> str:
    joined = " ".join(line.strip() for line in body if line.strip())
    match = re.search(r"af_audit_runtime::([A-Za-z0-9_:]+)", joined)
    if match:
        return "af_audit_runtime::" + match.group(1)
    ident = re.search(r"\b([a-z_][A-Za-z0-9_]*)\s*(?:\(|\.|;)", joined)
    return ident.group(1) if ident else joined[:48] or "unknown"


def write_scratch(header: list[str], helper: str, body: list[str]) -> tuple[int, int]:
    SANDBOX.mkdir(parents=True, exist_ok=True)
    (SANDBOX / "Cargo.toml").write_text(CARGO_TOML, encoding="utf-8")
    (SANDBOX / "src").mkdir(parents=True, exist_ok=True)
    generated = list(header)
    generated.append("")
    # Never include the in-crate forged_boundary helper: an external release
    # dependent has no such helper. A probe that calls it therefore fails on its
    # own span (unresolved/private construction), never on a shared helper line.
    generated.append("fn main() {")
    block_start = len(generated) + 1  # 1-based line of the first body line
    generated.extend(body)
    block_len = len(body)
    generated.append("}")
    generated.append("")
    SCRATCH_SRC.write_text("\n".join(generated), encoding="utf-8")
    return block_start, block_len


def compile_scratch() -> tuple[int, list[dict]]:
    env = dict(__import__("os").environ)
    env["CARGO_TARGET_DIR"] = str(REPO / "target/p35-probe-sandbox/target")
    proc = subprocess.run(
        [
            "cargo", "build", "--offline", "--message-format=json",
        ],
        cwd=SANDBOX,
        capture_output=True,
        text=True,
        env=env,
    )
    records: list[dict] = []
    for raw in proc.stdout.splitlines():
        try:
            records.append(json.loads(raw))
        except json.JSONDecodeError:
            continue
    return proc.returncode, records


def classify(probe: Probe, exit_code: int, records: list[dict], block_start: int, block_len: int) -> ProbeResult:
    body = clean_body(probe)
    symbol = target_symbol(probe, body)
    errors: list[dict] = []
    env_count = 0
    for record in records:
        if record.get("reason") != "compiler-message":
            continue
        msg = record.get("message", {})
        if msg.get("level") != "error":
            continue
        code = (msg.get("code") or {}).get("code")
        rendered = msg.get("message", "")
        is_env = code in ENVIRONMENT_CODES
        uncoded_private = code is None and PRIVATE_CONSTRUCTION in rendered
        if is_env:
            env_count += 1
        errors.append({"code": code, "rendered": rendered, "spans": msg.get("spans", [])})

    own_span_codes: list[str] = []
    span_desc: str | None = None
    block_end = block_start + max(block_len, 1)
    for error in errors:
        for span in error["spans"]:
            line = span.get("line_start", 0)
            if block_start <= line < block_end and span.get("is_primary", True):
                code = error["code"] or ("UNCATED_PRIVATE" if PRIVATE_CONSTRUCTION in error["rendered"] else "UNCATED")
                own_span_codes.append(code)
                span_desc = f"{span.get('file_name')}:{line}:{span.get('column_start')}"
                break

    accepted_own = [c for c in own_span_codes if c in ACCEPTED_CODES or c == "UNCATED_PRIVATE"]
    expected = accepted_own[0] if accepted_own else (own_span_codes[0] if own_span_codes else None)

    if exit_code == 0:
        verdict, detail = "FAIL", "probe compiled in isolation: no independent rejection"
    elif env_count:
        verdict, detail = "FAIL", f"environment failure present ({env_count})"
    elif not errors:
        verdict, detail = "FAIL", "nonzero exit but no error-level diagnostic parsed"
    elif not own_span_codes:
        verdict, detail = "FAIL", "no error span inside the probe's own lines (sibling pollution)"
    elif not accepted_own:
        verdict, detail = "FAIL", f"own-span error not of accepted nature: {own_span_codes}"
    else:
        verdict, detail = "INDEPENDENTLY_VERIFIED", "own-span accepted rejection"

    return ProbeResult(
        probe_id=probe.number,
        target_symbol=symbol,
        source_location=f"main.rs marker // {probe.number}",
        expected_error_nature="visibility/type/private-construction rejection",
        actual_error_code=expected,
        actual_error_span=span_desc,
        exit_code=exit_code,
        environment_errors=env_count,
        independent_verdict=verdict,
        detail=detail,
    )


def run_all() -> list[ProbeResult]:
    text = DENIED_SRC.read_text(encoding="utf-8")
    header, helper, probes = split_probes(text)
    if len(probes) != EXPECTED_PROBES:
        raise SystemExit(
            f"expected {EXPECTED_PROBES} numbered probes, parsed {len(probes)}"
        )
    results: list[ProbeResult] = []
    for index, probe in enumerate(probes, start=1):
        body = clean_body(probe)
        block_start, block_len = write_scratch(header, helper, body)
        exit_code, records = compile_scratch()
        results.append(classify(probe, exit_code, records, block_start, block_len))
        print(f"[{index:3d}/{EXPECTED_PROBES}] probe {probe.number:3d}: "
              f"{results[-1].independent_verdict}"
              f" {results[-1].actual_error_code or '-'}", flush=True)
    return results


def self_check() -> int:
    """Allowed builds; a denied probe rejects; a neutralized probe is FAIL."""
    failures: list[str] = []

    # 1. Allowed fixture must build.
    proc = subprocess.run(
        ["cargo", "build", "--offline"], cwd=ALLOWED_DIR,
        capture_output=True, text=True,
    )
    if proc.returncode != 0:
        failures.append("allowed probe failed to compile")

    # 2/3. Use probe #4 (non-primitive cast) and its neutralized form.
    text = DENIED_SRC.read_text(encoding="utf-8")
    header, helper, probes = split_probes(text)
    probe4 = next(p for p in probes if p.number == 4)

    # Original must independently reject with E0605.
    body = clean_body(probe4)
    block_start, block_len = write_scratch(header, helper, body)
    exit_code, records = compile_scratch()
    result = classify(probe4, exit_code, records, block_start, block_len)
    if result.independent_verdict != "INDEPENDENTLY_VERIFIED" or result.actual_error_code != "E0605":
        failures.append(f"probe #4 baseline not rejected as E0605: {result}")

    # Neutralized: remove the violating cast so the statement becomes legal.
    neutral = [line.replace(" as u8", "") for line in body]
    block_start, block_len = write_scratch(header, helper, neutral)
    exit_code, records = compile_scratch()
    neutral_result = classify(probe4, exit_code, records, block_start, block_len)
    if neutral_result.independent_verdict != "FAIL":
        failures.append("neutralized probe was not judged FAIL (detector cannot catch weak probes)")

    if failures:
        for failure in failures:
            print(f"SELF-CHECK FAIL: {failure}")
        return 1
    print("SELF-CHECK OK: allowed builds, denied rejects, neutralization is detected as FAIL")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-check", action="store_true", help="run detector self-check only")
    parser.add_argument("--report", type=Path, default=REPORT, help="JSON report output path")
    args = parser.parse_args()

    if args.self_check:
        return self_check()

    results = run_all()
    verified = [r for r in results if r.independent_verdict == "INDEPENDENTLY_VERIFIED"]
    failed = [r for r in results if r.independent_verdict != "INDEPENDENTLY_VERIFIED"]
    env_total = sum(r.environment_errors for r in results)
    summary = {
        "total_probes": len(results),
        "independently_verified": len(verified),
        "failed": len(failed),
        "failed_probes": len(failed),
        "environment_failures": env_total,
        "legacy_probe_count": 132,
        "p35_probe_count": 12,
        "p36_probe_count": 12,
        "p37_probe_count": 12,
        "p38_probe_count": 12,
        "p39_probe_count": 12,
        "p40_probe_count": 12,
        "p41_probe_count": 12,
        "p42_probe_count": 12,
        "p43_probe_count": 12,
        "p44_probe_count": 12,
        "p45_probe_count": 12,
        "p46_probe_count": 12,
        "evidence_epoch_probe_count": 12,
        "results": [asdict(r) for r in results],
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "results"}, indent=2))
    print(f"report -> {args.report}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
