#!/usr/bin/env bash
#
# Real subprocess evidence for the interactive runtime (v2).
#
# Launches the actual af-session, af-compose and af-bridge binaries (no
# mocks, no second executor) and keeps three evidence categories separate:
#
#   1. OS process launches  -> process-launches.jsonl
#      (real spawn event, PID, full args, stdin digest, output digest,
#       exit code, binary artifact digest, source/toolchain identity)
#   2. HTTP requests        -> http-exchanges.jsonl
#      (method, path, request digest, response digest, status code,
#       PID of the bridge process that served the request)
#   3. Logical assertions   -> assertions.jsonl
#      (target file, predicate, needle, pass/fail)
#
# Every HTTP exchange gets its own request/response file: unlike the v1
# layout, no output file is ever reused or overwritten (the v1 L09 defect).
# The v1 files, including the known L09 ledger/drift mismatch, are preserved
# verbatim under process-evidence/archive-l09-drift/.
#
# Stdlib only: bash, coreutils and the project binaries. No network beyond
# 127.0.0.1. No clock values are recorded.
#
# Usage: tools/run-interactive-runtime-evidence.sh [target/debug]
set -euo pipefail

BIN_DIR="${1:-target/debug}"
# Default output directory holds the formally bound debug-binary evidence.
# Set PROCESS_EVIDENCE_OUT to collect an additional run (for example against
# release binaries) without rewriting the bound evidence set.
OUT_DIR="${PROCESS_EVIDENCE_OUT:-docs/implementation/interactive-runtime/process-evidence}"
SESSION_BIN="$BIN_DIR/af-session"
COMPOSE_BIN="$BIN_DIR/af-compose"
BRIDGE_BIN="$BIN_DIR/af-bridge"
WORKFLOW="crates/af-composition/examples/workflow-output.workflow.json"
REACT_WORKFLOW="crates/af-composition/examples/react-bounded.workflow.json"

mkdir -p "$OUT_DIR"
PROCESS_LEDGER="$OUT_DIR/process-launches.jsonl"
HTTP_LEDGER="$OUT_DIR/http-exchanges.jsonl"
ASSERTION_LEDGER="$OUT_DIR/assertions.jsonl"
: > "$PROCESS_LEDGER"
: > "$HTTP_LEDGER"
: > "$ASSERTION_LEDGER"
FAILURES=0
PROCESSES=0
EXCHANGES=0
ASSERTIONS=0

SOURCE_REVISION="$(git rev-parse HEAD)"
TOOLCHAIN="$(rustc --version)"
EMPTY_SHA256="$(printf '' | sha256sum | cut -d' ' -f1)"

digest_of() {
  sha256sum "$1" | cut -d' ' -f1
}

assert_contains() {
  # assert_contains <assertion-id> <file> <needle> <label>
  local assertion_id="$1" file="$2" needle="$3" label="$4"
  ASSERTIONS=$((ASSERTIONS + 1))
  if grep -qF "$needle" "$file"; then
    printf '{"assertion_id":"%s","kind":"assertion","target":"%s","predicate":"contains","needle":%s,"result":"pass","label":"%s"}\n' \
      "$assertion_id" "$file" "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$needle")" "$label" \
      >> "$ASSERTION_LEDGER"
  else
    printf '{"assertion_id":"%s","kind":"assertion","target":"%s","predicate":"contains","needle":%s,"result":"fail","label":"%s"}\n' \
      "$assertion_id" "$file" "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$needle")" "$label" \
      >> "$ASSERTION_LEDGER"
    echo "ASSERTION FAILED ($assertion_id $label): missing $needle in $file" >&2
    FAILURES=$((FAILURES + 1))
  fi
}

assert_not_contains() {
  # assert_not_contains <assertion-id> <file> <needle> <label>
  local assertion_id="$1" file="$2" needle="$3" label="$4"
  ASSERTIONS=$((ASSERTIONS + 1))
  if ! grep -qF "$needle" "$file"; then
    printf '{"assertion_id":"%s","kind":"assertion","target":"%s","predicate":"not_contains","needle":%s,"result":"pass","label":"%s"}\n' \
      "$assertion_id" "$file" "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$needle")" "$label" \
      >> "$ASSERTION_LEDGER"
  else
    printf '{"assertion_id":"%s","kind":"assertion","target":"%s","predicate":"not_contains","needle":%s,"result":"fail","label":"%s"}\n' \
      "$assertion_id" "$file" "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$needle")" "$label" \
      >> "$ASSERTION_LEDGER"
    echo "ASSERTION FAILED ($assertion_id $label): forbidden $needle in $file" >&2
    FAILURES=$((FAILURES + 1))
  fi
}

assert_equal() {
  # assert_equal <assertion-id> <actual> <expected> <label>
  local assertion_id="$1" actual="$2" expected="$3" label="$4"
  ASSERTIONS=$((ASSERTIONS + 1))
  local result="pass"
  if [ "$actual" != "$expected" ]; then result="fail"; FAILURES=$((FAILURES + 1)); fi
  printf '{"assertion_id":"%s","kind":"assertion","predicate":"equals","actual":%s,"expected":%s,"result":"%s","label":"%s"}\n' \
    "$assertion_id" \
    "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$actual")" \
    "$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1]))' "$expected")" \
    "$result" "$label" >> "$ASSERTION_LEDGER"
  if [ "$result" = "fail" ]; then
    echo "ASSERTION FAILED ($assertion_id $label): $actual != $expected" >&2
  fi
}

record_process() {
  # record_process <launch-id> <binary> <stdin-file|-> <output-file> <pid>
  #                <exit-code> <args-json> [artifact=path ...]
  local launch_id="$1" binary="$2" stdin_file="$3" output_file="$4" pid="$5"
  local exit_code="$6" args_json="$7"
  shift 7
  local stdin_digest="$EMPTY_SHA256"
  if [ "$stdin_file" != "-" ]; then stdin_digest="$(digest_of "$stdin_file")"; fi
  local output_digest binary_digest
  output_digest="$(digest_of "$output_file")"
  binary_digest="$(digest_of "$binary")"
  PROCESSES=$((PROCESSES + 1))
  python3 -I - "$PROCESS_LEDGER" "$launch_id" "$binary" "$stdin_file" \
    "$output_file" "$pid" "$exit_code" "$args_json" "$stdin_digest" \
    "$output_digest" "$binary_digest" "$SOURCE_REVISION" "$TOOLCHAIN" "$@" <<'PY'
import hashlib, json, sys

(
    ledger, launch_id, binary, stdin_file, output_file, pid, exit_code,
    args_json, stdin_digest, output_digest, binary_digest, source_revision,
    toolchain,
) = sys.argv[1:14]
artifacts = []
for raw in sys.argv[14:]:
    role, _, path = raw.partition("=")
    with open(path, "rb") as handle:
        digest = hashlib.sha256(handle.read()).hexdigest()
    artifacts.append({"role": role, "path": path, "sha256": digest})
entry = {
    "launch_id": launch_id,
    "kind": "os_process",
    "binary": binary,
    "args": json.loads(args_json),
    "pid": int(pid),
    "stdin_file": None if stdin_file == "-" else stdin_file,
    "stdin_sha256": stdin_digest,
    "output_file": output_file,
    "output_sha256": output_digest,
    "exit_code": int(exit_code),
    "binary_sha256": binary_digest,
    "source_revision": source_revision,
    "toolchain": toolchain,
    "artifacts": artifacts,
}
with open(ledger, "a", encoding="utf-8") as handle:
    handle.write(json.dumps(entry, separators=(",", ":")) + "\n")
PY
}

spawn_capture() {
  # spawn_capture <launch-id> <binary> <stdin-file|-> <output-file> [artifact=path ...] -- <args...>
  local launch_id="$1" binary="$2" stdin_file="$3" output_file="$4"
  shift 4
  local artifacts=()
  while [ "$1" != "--" ]; do
    artifacts+=("$1")
    shift
  done
  shift
  local args_json
  args_json="$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1:]))' "$@")"
  if [ "$stdin_file" = "-" ]; then
    "$binary" "$@" > "$output_file" &
  else
    "$binary" "$@" < "$stdin_file" > "$output_file" &
  fi
  local pid=$!
  wait "$pid"
  local exit_code=$?
  if [ "${#artifacts[@]}" -eq 0 ]; then
    record_process "$launch_id" "$binary" "$stdin_file" "$output_file" \
      "$pid" "$exit_code" "$args_json"
  else
    record_process "$launch_id" "$binary" "$stdin_file" "$output_file" \
      "$pid" "$exit_code" "$args_json" "${artifacts[@]}"
  fi
  return "$exit_code"
}

# ---------------------------------------------------------------------------
# 1. Long-lived af-session: ten requests over one OS process, then
#    handler-free replay of the existing run inside that same process.
# ---------------------------------------------------------------------------
P01_IN="$OUT_DIR/p01-session-requests.jsonl"
P01_OUT="$OUT_DIR/p01-session-lifecycle.jsonl"
{
  printf '%s\n' '{"request_id":"r1","op":"ping","params":{}}'
  printf '%s\n' '{"request_id":"r2","op":"session.create","params":{"session_id":"evidence-session"}}'
  printf '%s\n' "$(python3 -I -c '
import json
doc = json.load(open("'"$WORKFLOW"'"))
print(json.dumps({"request_id":"r3","op":"run.prepare","params":{
  "session_id":"evidence-session","document":doc,
  "inputs":{"topic":"tide"},"run_id":"evidence-run"}}))')"
  printf '%s\n' '{"request_id":"r4","op":"run.start_driver","params":{"session_id":"evidence-session","run_id":"evidence-run"}}'
  printf '%s\n' '{"request_id":"r5","op":"run.status","params":{"session_id":"evidence-session","run_id":"evidence-run"}}'
  printf '%s\n' '{"request_id":"r6","op":"run.advance","params":{"session_id":"evidence-session","run_id":"evidence-run","max_turns":64}}'
  printf '%s\n' '{"request_id":"r7","op":"run.replay_existing","params":{"session_id":"evidence-session","run_id":"evidence-run"}}'
  printf '%s\n' '{"request_id":"r8","op":"run.export_bundle","params":{"session_id":"evidence-session","run_id":"evidence-run"}}'
  printf '%s\n' '{"request_id":"r9","op":"run.budget","params":{"session_id":"evidence-session","run_id":"evidence-run"}}'
  printf '%s\n' '{"request_id":"r10","op":"shutdown","params":{}}'
} > "$P01_IN"
spawn_capture "P01" "$SESSION_BIN" "$P01_IN" "$P01_OUT" -- stdio
assert_contains "A01" "$P01_OUT" '"ok":true' "P01 session ok"
assert_contains "A02" "$P01_OUT" '"handler_calls":0' "P01 replay no handler"
assert_contains "A03" "$P01_OUT" '"matches":true' "P01 replay matches"
assert_contains "A04" "$P01_OUT" '"status":"terminal"' "P01 terminal"
assert_equal "A05" "$(wc -l < "$P01_OUT")" "10" "P01 ten response lines"
assert_contains "A06" "$P01_OUT" '"protocol_version":1' "P01 protocol identity"

# ---------------------------------------------------------------------------
# 2. af-compose one-shot semantics: run, replay-demo, bundle, replay-existing.
# ---------------------------------------------------------------------------
P02_OUT="$OUT_DIR/p02-compose-run.txt"
spawn_capture "P02" "$COMPOSE_BIN" "-" "$P02_OUT" -- run "$WORKFLOW" --input topic=tide --id evidence-cli-run
assert_contains "A07" "$P02_OUT" "terminal=succeeded" "P02 terminal"
assert_contains "A08" "$P02_OUT" "handler_calls=1" "P02 one handler call"

P03_OUT="$OUT_DIR/p03-compose-replay-demo.txt"
spawn_capture "P03" "$COMPOSE_BIN" "-" "$P03_OUT" -- replay-demo "$WORKFLOW" --input topic=tide
assert_contains "A09" "$P03_OUT" "replay_handler_calls=0" "P03 replay zero handlers"
assert_contains "A10" "$P03_OUT" "replay_demo=fresh_run_then_full_journal" "P03 demo label"

P04_BUNDLE="$OUT_DIR/p04-replay-bundle.json"
P04_OUT="$OUT_DIR/p04-compose-bundle-export.txt"
spawn_capture "P04" "$COMPOSE_BIN" "-" "$P04_OUT" "bundle=$P04_BUNDLE" -- \
  bundle "$WORKFLOW" --input topic=tide --id evidence-bundle-run --export "$P04_BUNDLE"
assert_contains "A11" "$P04_OUT" "cross_process_restore=false" "P04 no restore claim"
assert_contains "A12" "$P04_OUT" "verification=verified" "P04 self verify"

P05_OUT="$OUT_DIR/p05-compose-replay-existing.txt"
spawn_capture "P05" "$COMPOSE_BIN" "-" "$P05_OUT" -- replay-existing "$P04_BUNDLE"
assert_contains "A13" "$P05_OUT" "handler_calls=0" "P05 zero handlers"
assert_contains "A14" "$P05_OUT" "verification=verified" "P05 verified"
assert_contains "A15" "$P05_OUT" "no_store_restored_no_execution" "P05 non-claim"

# ---------------------------------------------------------------------------
# 3. ReAct model-driven loop with a pre-dispatch model budget refusal.
# ---------------------------------------------------------------------------
P06_OUT="$OUT_DIR/p06-compose-react-run.txt"
spawn_capture "P06" "$COMPOSE_BIN" "-" "$P06_OUT" -- run "$REACT_WORKFLOW" --input "task=research tides"
assert_contains "A16" "$P06_OUT" "terminal=succeeded" "P06 react converged"
assert_contains "A17" "$P06_OUT" "SelectCaseChosen" "P06 reducer decisions"

# ---------------------------------------------------------------------------
# 4. af-bridge: one long-lived OS process; seven HTTP exchanges over the
#    loopback socket, each with its own request and response file.
# ---------------------------------------------------------------------------
TOKEN="evidence-secret-$$"
P07_LOG="$OUT_DIR/p07-bridge.log"
"$BRIDGE_BIN" --port 0 --token "$TOKEN" > "$P07_LOG" 2>&1 &
BRIDGE_PID=$!
cleanup() { kill "$BRIDGE_PID" 2>/dev/null || true; }
trap cleanup EXIT
BRIDGE_URL=""
for _ in $(seq 1 50); do
  if grep -q bridge_ready "$P07_LOG" 2>/dev/null; then
    BRIDGE_URL=$(sed -n 's/^bridge_ready=//p' "$P07_LOG" | head -1)
    break
  fi
  sleep 0.1
done
if [ -z "$BRIDGE_URL" ]; then
  echo "BRIDGE NEVER BECAME READY" >&2
  exit 2
fi
PORT="${BRIDGE_URL##*:}"
assert_contains "A18" "$P07_LOG" "bridge_ready=http://127.0.0.1:$PORT" "P07 bridge ready"

http_exchange() {
  # http_exchange <exchange-id> <method> <path> <token|-> <request-file|->
  local exchange_id="$1" method="$2" path="$3" token="$4" request_file="$5"
  local request_digest="$EMPTY_SHA256"
  if [ "$request_file" != "-" ]; then request_digest="$(digest_of "$request_file")"; fi
  local response_file="$OUT_DIR/${exchange_id,,}-response.txt"
  exec 9<>"/dev/tcp/127.0.0.1/$PORT"
  printf '%s %s HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n' "$method" "$path" >&9
  if [ "$token" != "-" ]; then printf 'Authorization: Bearer %s\r\n' "$token" >&9; fi
  if [ "$request_file" != "-" ]; then
    printf 'Content-Length: %s\r\n' "$(wc -c < "$request_file")" >&9
  fi
  printf '\r\n' >&9
  [ "$request_file" != "-" ] && cat "$request_file" >&9
  cat <&9 > "$response_file"
  exec 9<&-
  local status response_digest
  status=$(sed -n '1s/^[^ ]* //p' "$response_file" | cut -d' ' -f1)
  response_digest="$(digest_of "$response_file")"
  EXCHANGES=$((EXCHANGES + 1))
  python3 -I - "$HTTP_LEDGER" <<PY
import json, sys
entry = {
    "exchange_id": "$exchange_id",
    "kind": "http_request",
    "method": "$method",
    "path": "$path",
    "port": $PORT,
    "bridge_pid": $BRIDGE_PID,
    "token_present": $([ "$token" != "-" ] && echo True || echo False),
    "request_file": None if "$request_file" == "-" else "$request_file",
    "request_sha256": "$request_digest",
    "response_file": "$response_file",
    "response_sha256": "$response_digest",
    "status_code": "$status",
}
with open(sys.argv[1], "a", encoding="utf-8") as handle:
    handle.write(json.dumps(entry, separators=(",", ":")) + "\n")
PY
}

# 4a. Missing token is rejected with 401.
H01_REQ="$OUT_DIR/h01-request.txt"
: > "$H01_REQ"
http_exchange "H01" GET /api/health - "$H01_REQ"
assert_contains "A19" "$OUT_DIR/h01-response.txt" "401" "H01 unauthorized"

# 4b. Session creation.
H02_REQ="$OUT_DIR/h02-session-create-request.json"
printf '%s' '{"request_id":"b0","op":"session.create","params":{"session_id":"bridge-evidence"}}' > "$H02_REQ"
http_exchange "H02" POST /api/session "$TOKEN" "$H02_REQ"
assert_contains "A20" "$OUT_DIR/h02-response.txt" '"ok":true' "H02 create"

# 4c. First prepare: distinct file, distinct ledger row (the v1 L09 slot).
H03_REQ="$OUT_DIR/h03-session-prepare-b1-request.json"
python3 -I -c '
import json
doc = json.load(open("'"$WORKFLOW"'"))
print(json.dumps({"request_id":"b1","op":"run.prepare","params":{
  "session_id":"bridge-evidence","document":doc,
  "inputs":{"topic":"tide"},"run_id":"bridge-run"}}))' > "$H03_REQ"
http_exchange "H03" POST /api/session "$TOKEN" "$H03_REQ"
assert_contains "A21" "$OUT_DIR/h03-response.txt" '"ok":true' "H03 prepare b1"
assert_contains "A22" "$OUT_DIR/h03-response.txt" '"run_id":"bridge-run"' "H03 first run id"

# 4d. Second prepare: its own exchange row and response file (v1 dropped this
#     and overwrote the L09 file; here it is H04 with independent digests).
H04_REQ="$OUT_DIR/h04-session-prepare-b3-request.json"
python3 -I -c '
import json
doc = json.load(open("'"$WORKFLOW"'"))
print(json.dumps({"request_id":"b3","op":"run.prepare","params":{
  "session_id":"bridge-evidence","document":doc,
  "inputs":{"topic":"tide"},"run_id":"bridge-run-2"}}))' > "$H04_REQ"
http_exchange "H04" POST /api/session "$TOKEN" "$H04_REQ"
assert_contains "A23" "$OUT_DIR/h04-response.txt" '"ok":true' "H04 prepare b3"
assert_contains "A24" "$OUT_DIR/h04-response.txt" '"run_id":"bridge-run-2"' "H04 second run id"
H03_DIGEST="$(digest_of "$OUT_DIR/h03-response.txt")"
H04_DIGEST="$(digest_of "$OUT_DIR/h04-response.txt")"
if [ "$H03_DIGEST" = "$H04_DIGEST" ]; then
  echo "ASSERTION FAILED (A25): prepare responses were not distinguished" >&2
  FAILURES=$((FAILURES + 1))
  A25_RESULT="fail"
else
  A25_RESULT="pass"
fi
ASSERTIONS=$((ASSERTIONS + 1))
printf '{"assertion_id":"A25","kind":"assertion","predicate":"digests_differ","left":"%s","right":"%s","result":"%s","label":"H03/H04 independent response evidence"}\n' \
  "$H03_DIGEST" "$H04_DIGEST" "$A25_RESULT" >> "$ASSERTION_LEDGER"

# 4e. Start and replay over the socket.
H05_REQ="$OUT_DIR/h05-session-start-request.json"
printf '%s' '{"request_id":"b4","op":"run.start","params":{"session_id":"bridge-evidence","run_id":"bridge-run-2"}}' > "$H05_REQ"
http_exchange "H05" POST /api/session "$TOKEN" "$H05_REQ"
assert_contains "A26" "$OUT_DIR/h05-response.txt" '"terminal":"succeeded"' "H05 succeeded"

H06_REQ="$OUT_DIR/h06-session-replay-request.json"
printf '%s' '{"request_id":"b5","op":"run.replay_existing","params":{"session_id":"bridge-evidence","run_id":"bridge-run-2"}}' > "$H06_REQ"
http_exchange "H06" POST /api/session "$TOKEN" "$H06_REQ"
assert_contains "A27" "$OUT_DIR/h06-response.txt" '"handler_calls":0' "H06 no handlers"
assert_contains "A28" "$OUT_DIR/h06-response.txt" '"matches":true' "H06 matches"

# 4f. Explicit shutdown, then reap the bridge process and record its real
#     exit code as an OS process launch.
H07_REQ="$OUT_DIR/h07-shutdown-request.json"
printf '%s' '{}' > "$H07_REQ"
http_exchange "H07" POST /api/shutdown "$TOKEN" "$H07_REQ"
assert_contains "A29" "$OUT_DIR/h07-response.txt" "closing" "H07 shutdown"
wait "$BRIDGE_PID"
BRIDGE_EXIT=$?
trap - EXIT
P07_ARGS="$(python3 -I -c 'import json,sys;print(json.dumps(sys.argv[1:]))' --port 0 --token "$TOKEN")"
record_process "P07" "$BRIDGE_BIN" "-" "$P07_LOG" "$BRIDGE_PID" "$BRIDGE_EXIT" "$P07_ARGS"
assert_equal "A30" "$BRIDGE_EXIT" "0" "P07 bridge clean exit"

# Manifest with category separation and digest self-verification.
python3 -I - "$OUT_DIR" "$PROCESSES" "$EXCHANGES" "$ASSERTIONS" "$FAILURES" "$SOURCE_REVISION" "$TOOLCHAIN" <<'PY'
import hashlib, json, os, sys

out_dir, processes, exchanges, assertions, failures = sys.argv[1:6]
source_revision, toolchain = sys.argv[6], sys.argv[7]


def load_jsonl(name):
    with open(os.path.join(out_dir, name), encoding="utf-8") as handle:
        return [json.loads(line) for line in handle if line.strip()]


process_rows = load_jsonl("process-launches.jsonl")
http_rows = load_jsonl("http-exchanges.jsonl")
assertion_rows = load_jsonl("assertions.jsonl")

# Every recorded digest must match the file currently on disk.
for row in process_rows:
    with open(row["output_file"], "rb") as handle:
        actual = hashlib.sha256(handle.read()).hexdigest()
    assert actual == row["output_sha256"], f"output drift in {row['launch_id']}"
    with open(row["binary"], "rb") as handle:
        actual = hashlib.sha256(handle.read()).hexdigest()
    assert actual == row["binary_sha256"], f"binary drift in {row['launch_id']}"
    if row["stdin_file"] is not None:
        with open(row["stdin_file"], "rb") as handle:
            actual = hashlib.sha256(handle.read()).hexdigest()
        assert actual == row["stdin_sha256"], f"stdin drift in {row['launch_id']}"
    for artifact in row.get("artifacts", []):
        with open(artifact["path"], "rb") as handle:
            actual = hashlib.sha256(handle.read()).hexdigest()
        assert actual == artifact["sha256"], f"artifact drift {artifact['path']}"
for row in http_rows:
    with open(row["response_file"], "rb") as handle:
        actual = hashlib.sha256(handle.read()).hexdigest()
    assert actual == row["response_sha256"], f"response drift in {row['exchange_id']}"
    if row["request_file"] is not None:
        with open(row["request_file"], "rb") as handle:
            actual = hashlib.sha256(handle.read()).hexdigest()
        assert actual == row["request_sha256"], f"request drift in {row['exchange_id']}"

manifest = {
    "format": "agentflow.process-evidence.experimental-v2",
    "scope": "real_subprocess_launches_and_loopback_http",
    "category_separation": {
        "os_process_launches": "process-launches.jsonl",
        "http_requests": "http-exchanges.jsonl",
        "logical_assertions": "assertions.jsonl",
    },
    "os_process_launches": len(process_rows),
    "http_exchanges": len(http_rows),
    "assertions": len(assertion_rows),
    "assertion_failures": sum(1 for row in assertion_rows if row["result"] == "fail"),
    "unique_binaries": sorted({row["binary"] for row in process_rows}),
    "network": "127.0.0.1 loopback only; no external network",
    "identity": {
        "source_revision": source_revision,
        "toolchain": toolchain,
        "session_protocol_version": 1,
    },
    "v1_l09_defect": {
        "archive": "archive-l09-drift",
        "finding": "v1 second prepare overwrote l09-bridge-prepare.json after its ledger digest was recorded, and the exchange itself was absent from the ledger",
        "resolution": "v2 gives every exchange independent request/response files and ledger rows; see H03/H04 and assertion A25",
    },
    "non_claims": [
        "no production provider or shell entry point",
        "cross-process checkpoint restore remains blocked",
        "simulated local components, not a production agent platform",
        "HTTP exchanges are requests served by one bridge process, not additional OS spawns",
    ],
}
assert len(process_rows) == int(processes)
assert len(http_rows) == int(exchanges)
assert len(assertion_rows) == int(assertions)
assert manifest["assertion_failures"] == int(failures)
with open(os.path.join(out_dir, "process-evidence-manifest.json"), "w", encoding="utf-8") as handle:
    json.dump(manifest, handle, indent=2)
    handle.write("\n")
print(json.dumps({"os_process_launches": len(process_rows),
                  "http_exchanges": len(http_rows),
                  "assertions": len(assertion_rows),
                  "assertion_failures": manifest["assertion_failures"]}))
PY

if [ "$FAILURES" -ne 0 ]; then
  echo "PROCESS EVIDENCE FAILED: $FAILURES assertion(s)" >&2
  exit 1
fi
echo "PROCESS_EVIDENCE_OK processes=$PROCESSES http_exchanges=$EXCHANGES assertions=$ASSERTIONS out=$OUT_DIR"
