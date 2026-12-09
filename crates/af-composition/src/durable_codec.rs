//! Round31 versioned, reversible, bounded experimental codec for durable
//! runtime facts and checkpoint snapshots (`r31.codec.v1`).
//!
//! # Authority & scope
//!
//! Authorized by `AF-R31-DURABLE-GRANT-001` item 2:
//! * Explicitly versioned experimental persistence encoding (`r31.codec.v1`).
//! * Does **not** alter formal ABI, AFIDL, HashV1 (14 domains), 13 Opcodes,
//!   22 Journal Events, 11 Runtime Commands, or 5 Internal Decisions.
//! * Strictly injective length-prefixed UTF-8 framing (`{byte_len}:{utf8}`),
//!   with raw binary values (`Value::Bytes`, 32-byte digests) encoded as
//!   strict lowercase hex. Zero `from_utf8_lossy` anywhere.
//! * Strict bounded decoding: enforces maximum byte size, maximum collection
//!   size, maximum recursion depth, exact trailing-byte exhaustion, duplicate
//!   key/field rejection, closed-vocabulary validation, and digest
//!   recomputation.

use af_core::decimal::Decimal;
use af_core::value::{Duration, Float64, Timestamp, Value};
use af_durability::checkpoint::{
    CURRENT_CHECKPOINT_SCHEMA_VERSION, CheckpointStateSnapshot, JournalAnchor, PlanPin,
    STATE_SCHEMA_IDENTITY,
};
use af_durability::fencing::{ExecutionEpoch, RunIdentity};
use af_durability::journal::{
    JournalEventEnvelope, PAYLOAD_SCHEMA_VERSION_DRAFT, internal_payload_encoding, internal_sha2,
};
use af_durability::outbox::{AckKind, CommandId, CommandSlotKey, OutboxEntry, OutboxEntryState};
use af_durability::projection::SemanticStateProjection;
use af_ir::ComputationId;
use af_reference_interpreter::state::{
    AttemptPhase, AwaitState, CallSubflowState, ChildPhase, CommandPayload, CompensationEntry,
    CompensationPhase, CompensationState, ComputationInstanceState, ComputationOccurrence,
    EffectLedgerEntry, EffectReceiptState, EventPayload, HandleState, InstanceKind,
    InvocationPhase, InvocationState, IterateState, LifecyclePhase, MailboxSignal, OccurrencePath,
    OccurrenceStep, ParallelState, RaceState, RecordedDecision, ReferenceSemanticState, RetryState,
    RunContext, SelectState, SequenceState, TerminalOutcome, TimeoutState,
};
use af_spec::opcodes::{JOURNAL_EVENT_FAMILY, RUNTIME_COMMANDS};
use std::collections::{BTreeMap, BTreeSet};

/// Explicit experimental codec version tag.
pub const R31_CODEC_VERSION: &str = "r31.codec.v1";

/// Maximum encoded byte length accepted by the decoder (2 MiB).
pub const MAX_CODEC_BYTES: usize = 2 * 1024 * 1024;
/// Maximum item count in any single list/map/record/vector.
pub const MAX_COLLECTION_LEN: usize = 4096;
/// Maximum nesting depth for recursive `Value` trees.
pub const MAX_VALUE_DEPTH: usize = 32;

/// Strict codec failure reason (never silent, never best-effort).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecError {
    /// Stable diagnostic code.
    pub code: &'static str,
    /// Human-readable reason.
    pub detail: String,
}

impl CodecError {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for CodecError {}

// ---------------------------------------------------------------------------
// Injective length-prefixed UTF-8 frame writer & reader
// ---------------------------------------------------------------------------

/// Sequential length-prefixed UTF-8 frame writer. Every field is encoded as
/// `{byte_len}:{utf8_bytes}` with no inner delimiter character, so strings
/// containing `|`, `:`, `\0`, `\u{1}`, newlines, or arbitrary Unicode are
/// 100% injective and reversible.
#[derive(Debug, Default)]
pub struct FrameWriter {
    buf: String,
}

impl FrameWriter {
    /// Creates an empty writer.
    #[must_use]
    pub fn new() -> Self {
        Self { buf: String::new() }
    }

    /// Writes one raw UTF-8 string field prefixed by its exact byte length.
    pub fn write_str(&mut self, value: &str) {
        use std::fmt::Write as _;
        let _ = write!(self.buf, "{}:{value}", value.len());
    }

    /// Writes a `bool` as `"1"` or `"0"`.
    pub fn write_bool(&mut self, value: bool) {
        self.write_str(if value { "1" } else { "0" });
    }

    /// Writes a `u32`.
    pub fn write_u32(&mut self, value: u32) {
        self.write_str(&value.to_string());
    }

    /// Writes a `u64`.
    pub fn write_u64(&mut self, value: u64) {
        self.write_str(&value.to_string());
    }

    /// Writes an `i32`.
    pub fn write_i32(&mut self, value: i32) {
        self.write_str(&value.to_string());
    }

    /// Writes an `i64`.
    pub fn write_i64(&mut self, value: i64) {
        self.write_str(&value.to_string());
    }

    /// Writes a `usize` count.
    pub fn write_len(&mut self, len: usize) -> Result<(), CodecError> {
        if len > MAX_COLLECTION_LEN {
            return Err(CodecError::new(
                "codec_capacity_exceeded",
                format!("collection length {len} exceeds maximum {MAX_COLLECTION_LEN}"),
            ));
        }
        self.write_str(&len.to_string());
        Ok(())
    }

    /// Writes raw bytes losslessly as strict lowercase hex (no `from_utf8_lossy`).
    pub fn write_bytes_hex(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        if bytes.len() > MAX_CODEC_BYTES / 2 {
            return Err(CodecError::new(
                "codec_capacity_exceeded",
                format!("byte slice length {} exceeds maximum", bytes.len()),
            ));
        }
        self.write_str(&encode_lower_hex(bytes));
        Ok(())
    }

    /// Writes a 32-byte digest as 64 lowercase hex characters.
    pub fn write_digest32(&mut self, digest: &[u8; 32]) {
        self.write_str(&encode_lower_hex(digest));
    }

    /// Finalizes the encoded buffer, enforcing [`MAX_CODEC_BYTES`].
    pub fn finish(self) -> Result<String, CodecError> {
        if self.buf.len() > MAX_CODEC_BYTES {
            return Err(CodecError::new(
                "codec_capacity_exceeded",
                format!(
                    "encoded payload length {} exceeds maximum {MAX_CODEC_BYTES}",
                    self.buf.len()
                ),
            ));
        }
        Ok(self.buf)
    }
}

/// Strict sequential length-prefixed UTF-8 frame reader.
pub struct FrameReader<'a> {
    rest: &'a str,
}

impl<'a> FrameReader<'a> {
    /// Opens a reader enforcing [`MAX_CODEC_BYTES`].
    pub fn new(input: &'a str) -> Result<Self, CodecError> {
        if input.len() > MAX_CODEC_BYTES {
            return Err(CodecError::new(
                "codec_capacity_exceeded",
                format!(
                    "input length {} exceeds maximum {MAX_CODEC_BYTES}",
                    input.len()
                ),
            ));
        }
        Ok(Self { rest: input })
    }

    /// Reads one exact length-prefixed UTF-8 field.
    pub fn read_str(&mut self) -> Result<&'a str, CodecError> {
        let Some(colon) = self.rest.find(':') else {
            return Err(CodecError::new(
                "codec_truncated",
                "missing length prefix colon",
            ));
        };
        let len_raw = &self.rest[..colon];
        if len_raw.is_empty() || !len_raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(CodecError::new(
                "codec_invalid_length",
                format!("invalid length prefix {len_raw:?}"),
            ));
        }
        if len_raw.len() > 1 && len_raw.starts_with('0') {
            return Err(CodecError::new(
                "codec_noncanonical_length",
                format!("leading zero in length prefix {len_raw:?}"),
            ));
        }
        let len: usize = len_raw.parse().map_err(|_| {
            CodecError::new("codec_invalid_length", "length prefix overflowed usize")
        })?;
        let after_colon = &self.rest[colon + 1..];
        if after_colon.len() < len || !after_colon.is_char_boundary(len) {
            return Err(CodecError::new(
                "codec_truncated",
                format!(
                    "declared field length {len} exceeds remaining {} bytes or splits UTF-8",
                    after_colon.len()
                ),
            ));
        }
        let (value, tail) = after_colon.split_at(len);
        self.rest = tail;
        Ok(value)
    }

    /// Reads an owned string field.
    pub fn read_string(&mut self) -> Result<String, CodecError> {
        self.read_str().map(str::to_owned)
    }

    /// Reads a strict boolean (`"1"` or `"0"` only).
    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_str()? {
            "1" => Ok(true),
            "0" => Ok(false),
            other => Err(CodecError::new(
                "codec_invalid_type",
                format!("invalid bool token {other:?}"),
            )),
        }
    }

    /// Reads a strict `u32`.
    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        let raw = self.read_str()?;
        raw.parse::<u32>()
            .map_err(|_| CodecError::new("codec_invalid_type", format!("invalid u32 {raw:?}")))
    }

    /// Reads a strict `u64`.
    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        let raw = self.read_str()?;
        raw.parse::<u64>()
            .map_err(|_| CodecError::new("codec_invalid_type", format!("invalid u64 {raw:?}")))
    }

    /// Reads a strict `i32`.
    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let raw = self.read_str()?;
        raw.parse::<i32>()
            .map_err(|_| CodecError::new("codec_invalid_type", format!("invalid i32 {raw:?}")))
    }

    /// Reads a strict `i64`.
    pub fn read_i64(&mut self) -> Result<i64, CodecError> {
        let raw = self.read_str()?;
        raw.parse::<i64>()
            .map_err(|_| CodecError::new("codec_invalid_type", format!("invalid i64 {raw:?}")))
    }

    /// Reads a bounded collection length.
    pub fn read_len(&mut self) -> Result<usize, CodecError> {
        let raw = self.read_str()?;
        let len = raw.parse::<usize>().map_err(|_| {
            CodecError::new("codec_invalid_type", format!("invalid length {raw:?}"))
        })?;
        if len > MAX_COLLECTION_LEN {
            return Err(CodecError::new(
                "codec_capacity_exceeded",
                format!("collection length {len} exceeds maximum {MAX_COLLECTION_LEN}"),
            ));
        }
        Ok(len)
    }

    /// Reads strict lowercase-hex-encoded raw bytes.
    pub fn read_bytes_hex(&mut self) -> Result<Vec<u8>, CodecError> {
        let hex = self.read_str()?;
        decode_lower_hex(hex)
    }

    /// Reads a strict 32-byte digest from 64 lowercase hex characters.
    pub fn read_digest32(&mut self) -> Result<[u8; 32], CodecError> {
        let bytes = self.read_bytes_hex()?;
        if bytes.len() != 32 {
            return Err(CodecError::new(
                "codec_invalid_digest",
                format!("expected 32-byte digest, got {} bytes", bytes.len()),
            ));
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(out)
    }

    /// Verifies that no trailing bytes remain.
    pub fn finish(self) -> Result<(), CodecError> {
        if !self.rest.is_empty() {
            return Err(CodecError::new(
                "codec_trailing_bytes",
                format!("{} trailing unconsumed bytes", self.rest.len()),
            ));
        }
        Ok(())
    }
}

/// Encodes raw bytes as lowercase hex.
#[must_use]
pub fn encode_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0x0f)] as char);
    }
    out
}

/// Strictly decodes lowercase hex bytes. Rejects odd length or uppercase/non-hex chars.
pub fn decode_lower_hex(hex: &str) -> Result<Vec<u8>, CodecError> {
    if hex.len() % 2 != 0 {
        return Err(CodecError::new(
            "codec_invalid_hex",
            "hex string has odd length",
        ));
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = decode_lower_nibble(pair[0])?;
        let lo = decode_lower_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn decode_lower_nibble(byte: u8) -> Result<u8, CodecError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(CodecError::new(
            "codec_invalid_hex",
            format!("non-lowercase-hex byte 0x{byte:02x}"),
        )),
    }
}

// ---------------------------------------------------------------------------
// Value codec (all 19 af_core::Value variants)
// ---------------------------------------------------------------------------

/// Encodes a [`Value`] into a standalone `r31.codec.v1` string.
pub fn encode_value(value: &Value) -> Result<String, CodecError> {
    let mut writer = FrameWriter::new();
    writer.write_str(R31_CODEC_VERSION);
    writer.write_str("value");
    write_value(&mut writer, value, 0)?;
    writer.finish()
}

/// Strictly decodes a [`Value`] from a standalone `r31.codec.v1` string.
pub fn decode_value(encoded: &str) -> Result<Value, CodecError> {
    let mut reader = FrameReader::new(encoded)?;
    expect_header(&mut reader, "value")?;
    let value = read_value(&mut reader, 0)?;
    reader.finish()?;
    Ok(value)
}

fn write_value(w: &mut FrameWriter, value: &Value, depth: usize) -> Result<(), CodecError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(CodecError::new(
            "codec_depth_exceeded",
            format!("value nesting depth exceeds {MAX_VALUE_DEPTH}"),
        ));
    }
    match value {
        Value::Unit => w.write_str("unit"),
        Value::Null => w.write_str("null"),
        Value::Bool(b) => {
            w.write_str("bool");
            w.write_bool(*b);
        }
        Value::Int32(n) => {
            w.write_str("i32");
            w.write_i32(*n);
        }
        Value::UInt32(n) => {
            w.write_str("u32");
            w.write_u32(*n);
        }
        Value::Int64(n) => {
            w.write_str("i64");
            w.write_i64(*n);
        }
        Value::UInt64(n) => {
            w.write_str("u64");
            w.write_u64(*n);
        }
        Value::Decimal(d) => {
            w.write_str("decimal");
            w.write_str(d.as_str());
        }
        Value::Float64(f) => {
            w.write_str("f64");
            let canonical_bits = if f.get() == 0.0 {
                0.0f64.to_bits()
            } else {
                f.bits()
            };
            w.write_u64(canonical_bits);
        }
        Value::String(s) => {
            w.write_str("string");
            w.write_str(s);
        }
        Value::Bytes(bytes) => {
            w.write_str("bytes");
            w.write_bytes_hex(bytes)?;
        }
        Value::Timestamp(ts) => {
            w.write_str("timestamp");
            w.write_i64(ts.as_micros());
        }
        Value::Duration(dur) => {
            w.write_str("duration");
            w.write_i64(dur.as_micros());
        }
        Value::Enum(e) => {
            w.write_str("enum");
            w.write_str(e);
        }
        Value::List(items) => {
            w.write_str("list");
            w.write_len(items.len())?;
            for item in items {
                write_value(w, item, depth + 1)?;
            }
        }
        Value::Option(opt) => {
            w.write_str("option");
            match opt {
                None => w.write_bool(false),
                Some(inner) => {
                    w.write_bool(true);
                    write_value(w, inner, depth + 1)?;
                }
            }
        }
        Value::Map(entries) => {
            let mut seen = BTreeSet::new();
            for (k, _) in entries {
                if !seen.insert(k.as_str()) {
                    return Err(CodecError::new(
                        "codec_duplicate_field",
                        format!("duplicate map key {k:?}"),
                    ));
                }
            }
            w.write_str("map");
            w.write_len(entries.len())?;
            for (k, v) in entries {
                w.write_str(k);
                write_value(w, v, depth + 1)?;
            }
        }
        Value::Record(fields) => {
            let mut seen = BTreeSet::new();
            for (k, _) in fields {
                if !seen.insert(k.as_str()) {
                    return Err(CodecError::new(
                        "codec_duplicate_field",
                        format!("duplicate record field {k:?}"),
                    ));
                }
            }
            w.write_str("record");
            w.write_len(fields.len())?;
            for (k, v) in fields {
                w.write_str(k);
                write_value(w, v, depth + 1)?;
            }
        }
        Value::Variant { case, value } => {
            w.write_str("variant");
            w.write_str(case);
            write_value(w, value, depth + 1)?;
        }
    }
    Ok(())
}

fn read_value(r: &mut FrameReader<'_>, depth: usize) -> Result<Value, CodecError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(CodecError::new(
            "codec_depth_exceeded",
            format!("value nesting depth exceeds {MAX_VALUE_DEPTH}"),
        ));
    }
    match r.read_str()? {
        "unit" => Ok(Value::Unit),
        "null" => Ok(Value::Null),
        "bool" => Ok(Value::Bool(r.read_bool()?)),
        "i32" => Ok(Value::Int32(r.read_i32()?)),
        "u32" => Ok(Value::UInt32(r.read_u32()?)),
        "i64" => Ok(Value::Int64(r.read_i64()?)),
        "u64" => Ok(Value::UInt64(r.read_u64()?)),
        "decimal" => {
            let raw = r.read_str()?;
            let dec = Decimal::parse(raw).map_err(|e| {
                CodecError::new(
                    "codec_invalid_type",
                    format!("invalid decimal {raw:?}: {e}"),
                )
            })?;
            Ok(Value::Decimal(dec))
        }
        "f64" => {
            let bits = r.read_u64()?;
            let f = Float64::from_bits(bits).map_err(|e| {
                CodecError::new(
                    "codec_invalid_type",
                    format!("non-finite f64 bits {bits}: {e}"),
                )
            })?;
            Ok(Value::Float64(f))
        }
        "string" => Ok(Value::String(r.read_string()?)),
        "bytes" => Ok(Value::Bytes(r.read_bytes_hex()?)),
        "timestamp" => Ok(Value::Timestamp(Timestamp::new(r.read_i64()?))),
        "duration" => Ok(Value::Duration(Duration::new(r.read_i64()?))),
        "enum" => Ok(Value::Enum(r.read_string()?)),
        "list" => {
            let len = r.read_len()?;
            let mut items = Vec::with_capacity(len);
            for _ in 0..len {
                items.push(read_value(r, depth + 1)?);
            }
            Ok(Value::List(items))
        }
        "option" => {
            if r.read_bool()? {
                Ok(Value::Option(Some(Box::new(read_value(r, depth + 1)?))))
            } else {
                Ok(Value::Option(None))
            }
        }
        "map" => {
            let len = r.read_len()?;
            let mut entries = Vec::with_capacity(len);
            let mut seen = BTreeSet::new();
            for _ in 0..len {
                let k = r.read_string()?;
                if !seen.insert(k.clone()) {
                    return Err(CodecError::new(
                        "codec_duplicate_field",
                        format!("duplicate map key {k:?}"),
                    ));
                }
                let v = read_value(r, depth + 1)?;
                entries.push((k, v));
            }
            Ok(Value::Map(entries))
        }
        "record" => {
            let len = r.read_len()?;
            let mut fields = Vec::with_capacity(len);
            let mut seen = BTreeSet::new();
            for _ in 0..len {
                let k = r.read_string()?;
                if !seen.insert(k.clone()) {
                    return Err(CodecError::new(
                        "codec_duplicate_field",
                        format!("duplicate record field {k:?}"),
                    ));
                }
                let v = read_value(r, depth + 1)?;
                fields.push((k, v));
            }
            Ok(Value::Record(fields))
        }
        "variant" => {
            let case = r.read_string()?;
            let value = Box::new(read_value(r, depth + 1)?);
            Ok(Value::Variant { case, value })
        }
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unknown Value tag {other:?}"),
        )),
    }
}

// ---------------------------------------------------------------------------
// Occurrence, Enum helpers
// ---------------------------------------------------------------------------

fn write_occurrence(w: &mut FrameWriter, occ: &ComputationOccurrence) -> Result<(), CodecError> {
    w.write_u32(occ.plan_op.raw());
    let steps = occ.path.steps();
    w.write_len(steps.len())?;
    for step in steps {
        match *step {
            OccurrenceStep::Branch(n) => {
                w.write_str("B");
                w.write_u32(n);
            }
            OccurrenceStep::Iteration(n) => {
                w.write_str("I");
                w.write_u64(n);
            }
            OccurrenceStep::Occurrence(n) => {
                w.write_str("O");
                w.write_u32(n);
            }
        }
    }
    Ok(())
}

fn read_occurrence(r: &mut FrameReader<'_>) -> Result<ComputationOccurrence, CodecError> {
    let plan_op = ComputationId::from_raw(r.read_u32()?);
    let len = r.read_len()?;
    let mut path = OccurrencePath::root();
    for _ in 0..len {
        let step = match r.read_str()? {
            "B" => OccurrenceStep::Branch(r.read_u32()?),
            "I" => OccurrenceStep::Iteration(r.read_u64()?),
            "O" => OccurrenceStep::Occurrence(r.read_u32()?),
            other => {
                return Err(CodecError::new(
                    "codec_unknown_variant",
                    format!("unknown OccurrenceStep tag {other:?}"),
                ));
            }
        };
        path = path.child(step);
    }
    Ok(ComputationOccurrence { plan_op, path })
}

fn write_terminal_outcome(w: &mut FrameWriter, outcome: TerminalOutcome) {
    w.write_str(outcome.as_str());
}

fn read_terminal_outcome(r: &mut FrameReader<'_>) -> Result<TerminalOutcome, CodecError> {
    match r.read_str()? {
        "succeeded" => Ok(TerminalOutcome::Succeeded),
        "failed" => Ok(TerminalOutcome::Failed),
        "cancelled" => Ok(TerminalOutcome::Cancelled),
        "timed_out" => Ok(TerminalOutcome::TimedOut),
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unknown TerminalOutcome {other:?}"),
        )),
    }
}

fn write_effect_receipt_state(w: &mut FrameWriter, state: EffectReceiptState) {
    w.write_str(state.as_str());
}

fn read_effect_receipt_state(r: &mut FrameReader<'_>) -> Result<EffectReceiptState, CodecError> {
    match r.read_str()? {
        "applied" => Ok(EffectReceiptState::Applied),
        "not_applied" => Ok(EffectReceiptState::NotApplied),
        "partially_applied" => Ok(EffectReceiptState::PartiallyApplied),
        "still_unknown" => Ok(EffectReceiptState::StillUnknown),
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unknown EffectReceiptState {other:?}"),
        )),
    }
}

fn write_opt_string(w: &mut FrameWriter, value: Option<&str>) {
    match value {
        None => w.write_bool(false),
        Some(s) => {
            w.write_bool(true);
            w.write_str(s);
        }
    }
}

fn read_opt_string(r: &mut FrameReader<'_>) -> Result<Option<String>, CodecError> {
    if r.read_bool()? {
        Ok(Some(r.read_string()?))
    } else {
        Ok(None)
    }
}

fn write_opt_u64(w: &mut FrameWriter, value: Option<u64>) {
    match value {
        None => w.write_bool(false),
        Some(n) => {
            w.write_bool(true);
            w.write_u64(n);
        }
    }
}

fn read_opt_u64(r: &mut FrameReader<'_>) -> Result<Option<u64>, CodecError> {
    if r.read_bool()? {
        Ok(Some(r.read_u64()?))
    } else {
        Ok(None)
    }
}

fn write_opt_u32(w: &mut FrameWriter, value: Option<u32>) {
    match value {
        None => w.write_bool(false),
        Some(n) => {
            w.write_bool(true);
            w.write_u32(n);
        }
    }
}

fn read_opt_u32(r: &mut FrameReader<'_>) -> Result<Option<u32>, CodecError> {
    if r.read_bool()? {
        Ok(Some(r.read_u32()?))
    } else {
        Ok(None)
    }
}

fn write_opt_value(w: &mut FrameWriter, value: Option<&Value>) -> Result<(), CodecError> {
    match value {
        None => {
            w.write_bool(false);
            Ok(())
        }
        Some(v) => {
            w.write_bool(true);
            write_value(w, v, 0)
        }
    }
}

fn read_opt_value(r: &mut FrameReader<'_>) -> Result<Option<Value>, CodecError> {
    if r.read_bool()? {
        Ok(Some(read_value(r, 0)?))
    } else {
        Ok(None)
    }
}

fn expect_header(r: &mut FrameReader<'_>, kind: &str) -> Result<(), CodecError> {
    let version = r.read_str()?;
    if version != R31_CODEC_VERSION {
        return Err(CodecError::new(
            "codec_version_mismatch",
            format!("expected codec {R31_CODEC_VERSION}, got {version:?}"),
        ));
    }
    let actual_kind = r.read_str()?;
    if actual_kind != kind {
        return Err(CodecError::new(
            "codec_kind_mismatch",
            format!("expected codec kind {kind:?}, got {actual_kind:?}"),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// EventPayload codec (all 22 frozen Journal Event variants)
// ---------------------------------------------------------------------------

/// Encodes one [`EventPayload`] reversibly.
pub fn encode_event_payload(payload: &EventPayload) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("event_payload");
    write_event_payload(&mut w, payload)?;
    w.finish()
}

/// Decodes one [`EventPayload`] strictly.
pub fn decode_event_payload(encoded: &str) -> Result<EventPayload, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "event_payload")?;
    let payload = read_event_payload(&mut r)?;
    r.finish()?;
    Ok(payload)
}

fn write_event_payload(w: &mut FrameWriter, payload: &EventPayload) -> Result<(), CodecError> {
    w.write_str(payload.event_type());
    match payload {
        EventPayload::RunStarted
        | EventPayload::RunPauseRequested
        | EventPayload::RunResumeRequested
        | EventPayload::RunCancelRequested
        | EventPayload::MigrationApplied => {}
        EventPayload::InvocationPreparationOutcome { occurrence, ready } => {
            write_occurrence(w, occurrence)?;
            w.write_bool(*ready);
        }
        EventPayload::TaskAttemptStarted {
            occurrence,
            attempt,
        }
        | EventPayload::TaskAttemptLost {
            occurrence,
            attempt,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*attempt);
        }
        EventPayload::TaskAttemptOutcome {
            occurrence,
            attempt,
            outcome,
            output,
            failure,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*attempt);
            write_terminal_outcome(w, *outcome);
            write_opt_value(w, output.as_ref())?;
            write_opt_string(w, failure.as_deref());
        }
        EventPayload::EffectReceiptRecorded {
            effect_id,
            state,
            compensation_for_seq,
        } => {
            w.write_str(effect_id);
            write_effect_receipt_state(w, *state);
            write_opt_u64(w, *compensation_for_seq);
        }
        EventPayload::EffectReconciliationResolved { effect_id, state } => {
            w.write_str(effect_id);
            write_effect_receipt_state(w, *state);
        }
        EventPayload::SignalAccepted { correlation } => {
            write_value(w, correlation, 0)?;
        }
        EventPayload::TimerFired { timer_slot } => {
            w.write_str(timer_slot);
        }
        EventPayload::ObligationResolved {
            obligation_id,
            satisfied,
        } => {
            w.write_str(obligation_id);
            w.write_bool(*satisfied);
        }
        EventPayload::ChildStarted { child_run } => {
            w.write_str(child_run);
        }
        EventPayload::ChildTerminal {
            child_run,
            outcome,
            output,
        } => {
            w.write_str(child_run);
            write_terminal_outcome(w, *outcome);
            write_opt_value(w, output.as_ref())?;
        }
        EventPayload::SelectCaseChosen {
            occurrence,
            ordinal,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*ordinal);
        }
        EventPayload::RaceWinnerChosen { occurrence, branch } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*branch);
        }
        EventPayload::IterationGuardDecision {
            occurrence,
            iteration,
            proceed,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u64(*iteration);
            w.write_bool(*proceed);
        }
        EventPayload::RetryDecision {
            occurrence,
            proceed,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_bool(*proceed);
        }
        EventPayload::AttemptRetryDecision {
            occurrence,
            attempt,
            proceed,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*attempt);
            w.write_bool(*proceed);
        }
        EventPayload::ManualRecoveryResolution {
            occurrence,
            attempt,
            closed,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*attempt);
            w.write_bool(*closed);
        }
    }
    Ok(())
}

fn read_event_payload(r: &mut FrameReader<'_>) -> Result<EventPayload, CodecError> {
    let tag = r.read_str()?;
    if !JOURNAL_EVENT_FAMILY.contains(&tag) {
        return Err(CodecError::new(
            "codec_unknown_variant",
            format!("event type {tag:?} is outside frozen 22-event family"),
        ));
    }
    match tag {
        "RunStarted" => Ok(EventPayload::RunStarted),
        "RunPauseRequested" => Ok(EventPayload::RunPauseRequested),
        "RunResumeRequested" => Ok(EventPayload::RunResumeRequested),
        "RunCancelRequested" => Ok(EventPayload::RunCancelRequested),
        "MigrationApplied" => Ok(EventPayload::MigrationApplied),
        "InvocationPreparationOutcome" => Ok(EventPayload::InvocationPreparationOutcome {
            occurrence: read_occurrence(r)?,
            ready: r.read_bool()?,
        }),
        "TaskAttemptStarted" => Ok(EventPayload::TaskAttemptStarted {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
        }),
        "TaskAttemptOutcome" => Ok(EventPayload::TaskAttemptOutcome {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
            outcome: read_terminal_outcome(r)?,
            output: read_opt_value(r)?,
            failure: read_opt_string(r)?,
        }),
        "TaskAttemptLost" => Ok(EventPayload::TaskAttemptLost {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
        }),
        "EffectReceiptRecorded" => Ok(EventPayload::EffectReceiptRecorded {
            effect_id: r.read_string()?,
            state: read_effect_receipt_state(r)?,
            compensation_for_seq: read_opt_u64(r)?,
        }),
        "EffectReconciliationResolved" => Ok(EventPayload::EffectReconciliationResolved {
            effect_id: r.read_string()?,
            state: read_effect_receipt_state(r)?,
        }),
        "SignalAccepted" => Ok(EventPayload::SignalAccepted {
            correlation: read_value(r, 0)?,
        }),
        "TimerFired" => Ok(EventPayload::TimerFired {
            timer_slot: r.read_string()?,
        }),
        "ObligationResolved" => Ok(EventPayload::ObligationResolved {
            obligation_id: r.read_string()?,
            satisfied: r.read_bool()?,
        }),
        "ChildStarted" => Ok(EventPayload::ChildStarted {
            child_run: r.read_string()?,
        }),
        "ChildTerminal" => Ok(EventPayload::ChildTerminal {
            child_run: r.read_string()?,
            outcome: read_terminal_outcome(r)?,
            output: read_opt_value(r)?,
        }),
        "SelectCaseChosen" => Ok(EventPayload::SelectCaseChosen {
            occurrence: read_occurrence(r)?,
            ordinal: r.read_u32()?,
        }),
        "RaceWinnerChosen" => Ok(EventPayload::RaceWinnerChosen {
            occurrence: read_occurrence(r)?,
            branch: r.read_u32()?,
        }),
        "IterationGuardDecision" => Ok(EventPayload::IterationGuardDecision {
            occurrence: read_occurrence(r)?,
            iteration: r.read_u64()?,
            proceed: r.read_bool()?,
        }),
        "RetryDecision" => Ok(EventPayload::RetryDecision {
            occurrence: read_occurrence(r)?,
            proceed: r.read_bool()?,
        }),
        "AttemptRetryDecision" => Ok(EventPayload::AttemptRetryDecision {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
            proceed: r.read_bool()?,
        }),
        "ManualRecoveryResolution" => Ok(EventPayload::ManualRecoveryResolution {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
            closed: r.read_bool()?,
        }),
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unhandled event type {other:?}"),
        )),
    }
}

// ---------------------------------------------------------------------------
// CommandPayload codec (all 11 frozen Runtime Command variants)
// ---------------------------------------------------------------------------

/// Encodes one [`CommandPayload`] reversibly.
pub fn encode_command_payload(payload: &CommandPayload) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("command_payload");
    write_command_payload(&mut w, payload)?;
    w.finish()
}

/// Decodes one [`CommandPayload`] strictly.
pub fn decode_command_payload(encoded: &str) -> Result<CommandPayload, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "command_payload")?;
    let payload = read_command_payload(&mut r)?;
    r.finish()?;
    Ok(payload)
}

fn write_command_payload(w: &mut FrameWriter, payload: &CommandPayload) -> Result<(), CodecError> {
    w.write_str(payload.command());
    match payload {
        CommandPayload::ResolveInvocationPreparation { occurrence }
        | CommandPayload::ArmWait { occurrence }
        | CommandPayload::CancelWait { occurrence }
        | CommandPayload::StartChildExecution { occurrence }
        | CommandPayload::CancelChildExecution { occurrence } => {
            write_occurrence(w, occurrence)?;
        }
        CommandPayload::ScheduleTaskAttempt {
            occurrence,
            attempt,
        }
        | CommandPayload::CancelTaskAttempt {
            occurrence,
            attempt,
        } => {
            write_occurrence(w, occurrence)?;
            w.write_u32(*attempt);
        }
        CommandPayload::ScheduleTimer { timer_slot }
        | CommandPayload::CancelTimer { timer_slot } => {
            w.write_str(timer_slot);
        }
        CommandPayload::EvaluateRuntimeObligation { obligation_slot }
        | CommandPayload::CancelRuntimeObligation { obligation_slot } => {
            w.write_str(obligation_slot);
        }
    }
    Ok(())
}

fn read_command_payload(r: &mut FrameReader<'_>) -> Result<CommandPayload, CodecError> {
    let tag = r.read_str()?;
    if !RUNTIME_COMMANDS.contains(&tag) {
        return Err(CodecError::new(
            "codec_unknown_variant",
            format!("command type {tag:?} is outside frozen 11-command closure"),
        ));
    }
    match tag {
        "ResolveInvocationPreparation" => Ok(CommandPayload::ResolveInvocationPreparation {
            occurrence: read_occurrence(r)?,
        }),
        "ScheduleTaskAttempt" => Ok(CommandPayload::ScheduleTaskAttempt {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
        }),
        "CancelTaskAttempt" => Ok(CommandPayload::CancelTaskAttempt {
            occurrence: read_occurrence(r)?,
            attempt: r.read_u32()?,
        }),
        "ScheduleTimer" => Ok(CommandPayload::ScheduleTimer {
            timer_slot: r.read_string()?,
        }),
        "CancelTimer" => Ok(CommandPayload::CancelTimer {
            timer_slot: r.read_string()?,
        }),
        "ArmWait" => Ok(CommandPayload::ArmWait {
            occurrence: read_occurrence(r)?,
        }),
        "CancelWait" => Ok(CommandPayload::CancelWait {
            occurrence: read_occurrence(r)?,
        }),
        "StartChildExecution" => Ok(CommandPayload::StartChildExecution {
            occurrence: read_occurrence(r)?,
        }),
        "CancelChildExecution" => Ok(CommandPayload::CancelChildExecution {
            occurrence: read_occurrence(r)?,
        }),
        "EvaluateRuntimeObligation" => Ok(CommandPayload::EvaluateRuntimeObligation {
            obligation_slot: r.read_string()?,
        }),
        "CancelRuntimeObligation" => Ok(CommandPayload::CancelRuntimeObligation {
            obligation_slot: r.read_string()?,
        }),
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unhandled command type {other:?}"),
        )),
    }
}

// ---------------------------------------------------------------------------
// JournalEventEnvelope & OutboxEntry reversible codecs with digest checks
// ---------------------------------------------------------------------------

/// Encodes a complete [`JournalEventEnvelope`] reversibly.
pub fn encode_journal_envelope(env: &JournalEventEnvelope) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("journal_envelope");
    write_journal_envelope(&mut w, env)?;
    w.finish()
}

/// Decodes and strictly verifies a [`JournalEventEnvelope`]:
/// recomputes `payload_digest` from the decoded [`EventPayload`], checks
/// `event_type == payload.event_type()`, and verifies frozen family membership.
pub fn decode_journal_envelope(encoded: &str) -> Result<JournalEventEnvelope, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "journal_envelope")?;
    let env = read_journal_envelope(&mut r)?;
    r.finish()?;
    Ok(env)
}

pub(crate) fn write_journal_envelope(
    w: &mut FrameWriter,
    env: &JournalEventEnvelope,
) -> Result<(), CodecError> {
    w.write_str(&env.event_id);
    w.write_str(&env.event_key);
    w.write_str(&env.run_id);
    w.write_u64(env.execution_epoch);
    w.write_u64(env.journal_seq);
    w.write_str(env.event_type);
    w.write_u32(env.payload_schema_version);
    write_opt_u64(w, env.logical_time);
    w.write_str(&env.source);
    w.write_str(&env.target);
    write_opt_string(w, env.causation.as_deref());
    write_event_payload(w, &env.payload)?;
    w.write_digest32(&env.payload_digest);
    w.write_digest32(&env.dedupe_digest);
    write_opt_u64(w, env.committed_at);
    Ok(())
}

pub(crate) fn read_journal_envelope(
    r: &mut FrameReader<'_>,
) -> Result<JournalEventEnvelope, CodecError> {
    let event_id = r.read_string()?;
    let event_key = r.read_string()?;
    let run_id = r.read_string()?;
    let execution_epoch = r.read_u64()?;
    let journal_seq = r.read_u64()?;
    let declared_type = r.read_str()?;
    let payload_schema_version = r.read_u32()?;
    if payload_schema_version != PAYLOAD_SCHEMA_VERSION_DRAFT {
        return Err(CodecError::new(
            "codec_schema_mismatch",
            format!("unsupported payload_schema_version {payload_schema_version}"),
        ));
    }
    let logical_time = read_opt_u64(r)?;
    let source = r.read_string()?;
    let target = r.read_string()?;
    let causation = read_opt_string(r)?;
    let payload = read_event_payload(r)?;
    let payload_digest = r.read_digest32()?;
    let dedupe_digest = r.read_digest32()?;
    let committed_at = read_opt_u64(r)?;

    let event_type = payload.event_type();
    if declared_type != event_type {
        return Err(CodecError::new(
            "codec_payload_type_mismatch",
            format!("declared event_type {declared_type:?} != payload type {event_type:?}"),
        ));
    }
    let recomputed_digest = internal_sha2(&internal_payload_encoding(&payload));
    if recomputed_digest != payload_digest {
        return Err(CodecError::new(
            "codec_digest_mismatch",
            format!(
                "envelope seq {journal_seq} payload_digest mismatch (recomputed {} vs recorded {})",
                encode_lower_hex(&recomputed_digest),
                encode_lower_hex(&payload_digest)
            ),
        ));
    }
    Ok(JournalEventEnvelope {
        event_id,
        event_key,
        run_id,
        execution_epoch,
        journal_seq,
        event_type,
        payload_schema_version,
        logical_time,
        source,
        target,
        causation,
        payload,
        payload_digest,
        dedupe_digest,
        committed_at,
    })
}

fn write_outbox_state(w: &mut FrameWriter, state: OutboxEntryState) {
    match state {
        OutboxEntryState::Pending => w.write_str("PENDING"),
        OutboxEntryState::Dispatching => w.write_str("DISPATCHING"),
        OutboxEntryState::Delivered { ack } => {
            w.write_str(match ack {
                AckKind::Accepted => "DELIVERED/ACCEPTED",
                AckKind::Duplicate => "DELIVERED/DUPLICATE",
                AckKind::AlreadySatisfied => "DELIVERED/ALREADY_SATISFIED",
            });
        }
        OutboxEntryState::RetryableTransport => w.write_str("RETRYABLE_TRANSPORT"),
        OutboxEntryState::TransportTerminal => w.write_str("TRANSPORT_TERMINAL"),
    }
}

fn read_outbox_state(r: &mut FrameReader<'_>) -> Result<OutboxEntryState, CodecError> {
    match r.read_str()? {
        "PENDING" => Ok(OutboxEntryState::Pending),
        "DISPATCHING" => Ok(OutboxEntryState::Dispatching),
        "DELIVERED/ACCEPTED" => Ok(OutboxEntryState::Delivered {
            ack: AckKind::Accepted,
        }),
        "DELIVERED/DUPLICATE" => Ok(OutboxEntryState::Delivered {
            ack: AckKind::Duplicate,
        }),
        "DELIVERED/ALREADY_SATISFIED" => Ok(OutboxEntryState::Delivered {
            ack: AckKind::AlreadySatisfied,
        }),
        "RETRYABLE_TRANSPORT" => Ok(OutboxEntryState::RetryableTransport),
        "TRANSPORT_TERMINAL" => Ok(OutboxEntryState::TransportTerminal),
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unknown OutboxEntryState {other:?}"),
        )),
    }
}

/// Encodes one [`OutboxEntry`] reversibly.
pub fn encode_outbox_entry(entry: &OutboxEntry) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("outbox_entry");
    write_outbox_entry(&mut w, entry)?;
    w.finish()
}

/// Decodes and strictly verifies one [`OutboxEntry`] against `(run_id, epoch)`.
/// Recomputes `CommandId::derive` and `payload_digest` from the decoded command
/// payload and verifies `command_type` belongs to the frozen 11-command closure.
pub fn decode_outbox_entry(
    encoded: &str,
    run_id: &str,
    epoch: u64,
) -> Result<OutboxEntry, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "outbox_entry")?;
    let entry = read_outbox_entry(&mut r, run_id, epoch)?;
    r.finish()?;
    Ok(entry)
}

pub(crate) fn write_outbox_entry(
    w: &mut FrameWriter,
    entry: &OutboxEntry,
) -> Result<(), CodecError> {
    w.write_digest32(&entry.command_id.0);
    w.write_str(entry.command_type);
    w.write_str(&entry.slot.0);
    write_command_payload(w, &entry.payload)?;
    w.write_digest32(&entry.payload_digest);
    write_outbox_state(w, entry.state);
    Ok(())
}

pub(crate) fn read_outbox_entry(
    r: &mut FrameReader<'_>,
    run_id: &str,
    epoch: u64,
) -> Result<OutboxEntry, CodecError> {
    let command_id = CommandId(r.read_digest32()?);
    let declared_type = r.read_str()?;
    let slot = CommandSlotKey(r.read_string()?);
    let payload = read_command_payload(r)?;
    let payload_digest = r.read_digest32()?;
    let state = read_outbox_state(r)?;

    let command_type = payload.command();
    if declared_type != command_type {
        return Err(CodecError::new(
            "codec_payload_type_mismatch",
            format!("declared command_type {declared_type:?} != payload command {command_type:?}"),
        ));
    }
    let expected_id = CommandId::derive(
        &RunIdentity {
            run_id: run_id.to_owned(),
            epoch: ExecutionEpoch(epoch),
        },
        &slot,
    );
    if command_id != expected_id {
        return Err(CodecError::new(
            "codec_identity_mismatch",
            format!(
                "command_id {} does not match derived {} for slot {:?}",
                command_id.hex(),
                expected_id.hex(),
                slot.0
            ),
        ));
    }
    let recomputed_digest = internal_sha2(format!("{payload:?}").as_bytes());
    if recomputed_digest != payload_digest {
        return Err(CodecError::new(
            "codec_digest_mismatch",
            format!(
                "command {} payload_digest mismatch (recomputed {} vs recorded {})",
                command_id.hex(),
                encode_lower_hex(&recomputed_digest),
                encode_lower_hex(&payload_digest)
            ),
        ));
    }
    Ok(OutboxEntry {
        command_id,
        command_type,
        slot,
        payload,
        payload_digest,
        state,
    })
}

// ---------------------------------------------------------------------------
// ReferenceSemanticState & CheckpointStateSnapshot reversible codec
// ---------------------------------------------------------------------------

/// Encodes a complete [`ReferenceSemanticState`] reversibly.
pub fn encode_semantic_state(state: &ReferenceSemanticState) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("semantic_state");
    write_semantic_state(&mut w, state)?;
    w.finish()
}

/// Decodes a complete [`ReferenceSemanticState`] strictly.
pub fn decode_semantic_state(encoded: &str) -> Result<ReferenceSemanticState, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "semantic_state")?;
    let state = read_semantic_state(&mut r)?;
    r.finish()?;
    Ok(state)
}

/// Encodes a full reversible Checkpoint snapshot together with its bound
/// `turn_no` and `reducer_revision`.
pub fn encode_checkpoint_snapshot(
    turn_no: u64,
    reducer_revision: &str,
    snapshot: &CheckpointStateSnapshot,
) -> Result<String, CodecError> {
    let mut w = FrameWriter::new();
    w.write_str(R31_CODEC_VERSION);
    w.write_str("checkpoint_snapshot");
    w.write_u64(turn_no);
    w.write_str(reducer_revision);
    w.write_u32(snapshot.schema_version);
    w.write_str(&snapshot.run_id);
    w.write_u64(snapshot.execution_epoch);
    w.write_str(&snapshot.plan.ir_digest_hex);
    w.write_str(&snapshot.plan.semantics_version);
    w.write_u32(snapshot.plan.max_task_attempts);
    w.write_u64(snapshot.processed_journal_seq);
    w.write_u64(snapshot.journal_anchor.journal_seq);
    w.write_digest32(&snapshot.journal_anchor.anchor_digest);
    w.write_str(snapshot.state_schema_identity);
    w.write_digest32(&snapshot.state_projection_digest);
    write_semantic_state(&mut w, &snapshot.state)?;
    w.finish()
}

/// Decoded full reversible checkpoint record.
#[derive(Debug, Clone)]
pub struct DecodedCheckpointRecord {
    /// Committed turn ordinal anchored by this checkpoint.
    pub turn_no: u64,
    /// Bound reducer revision.
    pub reducer_revision: String,
    /// Complete reconstructed [`CheckpointStateSnapshot`].
    pub snapshot: CheckpointStateSnapshot,
}

/// Decodes a full reversible Checkpoint snapshot and verifies its strong
/// object closure (`SemanticStateProjection::of(&state).digest()`).
pub fn decode_checkpoint_snapshot(encoded: &str) -> Result<DecodedCheckpointRecord, CodecError> {
    let mut r = FrameReader::new(encoded)?;
    expect_header(&mut r, "checkpoint_snapshot")?;
    let turn_no = r.read_u64()?;
    let reducer_revision = r.read_string()?;
    let schema_version = r.read_u32()?;
    if schema_version != CURRENT_CHECKPOINT_SCHEMA_VERSION {
        return Err(CodecError::new(
            "codec_schema_mismatch",
            format!("unsupported checkpoint schema_version {schema_version}"),
        ));
    }
    let run_id = r.read_string()?;
    let execution_epoch = r.read_u64()?;
    let plan = PlanPin {
        ir_digest_hex: r.read_string()?,
        semantics_version: r.read_string()?,
        max_task_attempts: r.read_u32()?,
    };
    let processed_journal_seq = r.read_u64()?;
    let journal_anchor = JournalAnchor {
        journal_seq: r.read_u64()?,
        anchor_digest: r.read_digest32()?,
    };
    let state_schema = r.read_str()?;
    if state_schema != STATE_SCHEMA_IDENTITY {
        return Err(CodecError::new(
            "codec_schema_mismatch",
            format!("unknown state_schema_identity {state_schema:?}"),
        ));
    }
    let state_projection_digest = r.read_digest32()?;
    let state = read_semantic_state(&mut r)?;
    r.finish()?;

    let recomputed = SemanticStateProjection::of(&state).digest();
    if recomputed != state_projection_digest {
        return Err(CodecError::new(
            "codec_closure_mismatch",
            format!(
                "checkpoint projection digest mismatch (recomputed {} vs recorded {})",
                encode_lower_hex(&recomputed),
                encode_lower_hex(&state_projection_digest)
            ),
        ));
    }
    Ok(DecodedCheckpointRecord {
        turn_no,
        reducer_revision,
        snapshot: CheckpointStateSnapshot {
            schema_version,
            run_id,
            execution_epoch,
            plan,
            processed_journal_seq,
            journal_anchor,
            state_schema_identity: STATE_SCHEMA_IDENTITY,
            state,
            state_projection_digest,
        },
    })
}

fn write_semantic_state(
    w: &mut FrameWriter,
    state: &ReferenceSemanticState,
) -> Result<(), CodecError> {
    w.write_str(&state.run.run_id);
    w.write_u32(state.run.execution_epoch);
    w.write_u64(state.journal_head_seq);
    w.write_u64(state.processed_journal_seq);

    w.write_len(state.instances.len())?;
    for (key, inst) in &state.instances {
        w.write_str(key);
        write_instance(w, inst)?;
    }

    w.write_len(state.values.len())?;
    for (occ_key, slots) in &state.values {
        w.write_str(occ_key);
        w.write_len(slots.len())?;
        for (&slot, val) in slots {
            w.write_u32(slot);
            write_value(w, val, 0)?;
        }
    }

    w.write_len(state.mailbox.len())?;
    for sig in &state.mailbox {
        w.write_str(&sig.event_key);
        w.write_u64(sig.journal_seq);
        write_value(w, &sig.correlation, 0)?;
        w.write_bool(sig.consumed);
    }

    w.write_len(state.effects.len())?;
    for eff in &state.effects {
        w.write_u64(eff.commit_seq);
        w.write_str(&eff.effect_id);
        write_effect_receipt_state(w, eff.state);
        w.write_bool(eff.compensation_closed);
    }

    match &state.root {
        None => w.write_bool(false),
        Some(occ) => {
            w.write_bool(true);
            write_occurrence(w, occ)?;
        }
    }
    match state.workflow_outcome {
        None => w.write_bool(false),
        Some(out) => {
            w.write_bool(true);
            write_terminal_outcome(w, out);
        }
    }
    w.write_bool(state.cancel_requested);

    w.write_len(state.processed_keys.len())?;
    for (k, &seq) in &state.processed_keys {
        w.write_str(k);
        w.write_u64(seq);
    }

    w.write_len(state.recorded_decisions.len())?;
    for dec in &state.recorded_decisions {
        w.write_str(&dec.event_key);
        w.write_u64(dec.journal_seq);
        write_event_payload(w, &dec.payload)?;
    }
    Ok(())
}

fn read_semantic_state(r: &mut FrameReader<'_>) -> Result<ReferenceSemanticState, CodecError> {
    let run = RunContext {
        run_id: r.read_string()?,
        execution_epoch: r.read_u32()?,
    };
    let journal_head_seq = r.read_u64()?;
    let processed_journal_seq = r.read_u64()?;

    let inst_len = r.read_len()?;
    let mut instances = BTreeMap::new();
    for _ in 0..inst_len {
        let key = r.read_string()?;
        let inst = read_instance(r)?;
        if inst.occurrence.key() != key {
            return Err(CodecError::new(
                "codec_identity_mismatch",
                format!(
                    "instance map key {key:?} != occurrence key {:?}",
                    inst.occurrence.key()
                ),
            ));
        }
        if instances.insert(key.clone(), inst).is_some() {
            return Err(CodecError::new(
                "codec_duplicate_field",
                format!("duplicate instance key {key:?}"),
            ));
        }
    }

    let val_len = r.read_len()?;
    let mut values = BTreeMap::new();
    for _ in 0..val_len {
        let occ_key = r.read_string()?;
        let slot_len = r.read_len()?;
        let mut slots = BTreeMap::new();
        for _ in 0..slot_len {
            let slot = r.read_u32()?;
            let val = read_value(r, 0)?;
            if slots.insert(slot, val).is_some() {
                return Err(CodecError::new(
                    "codec_duplicate_field",
                    format!("duplicate value slot {slot} in {occ_key:?}"),
                ));
            }
        }
        if values.insert(occ_key.clone(), slots).is_some() {
            return Err(CodecError::new(
                "codec_duplicate_field",
                format!("duplicate value map key {occ_key:?}"),
            ));
        }
    }

    let mb_len = r.read_len()?;
    let mut mailbox = Vec::with_capacity(mb_len);
    for _ in 0..mb_len {
        mailbox.push(MailboxSignal {
            event_key: r.read_string()?,
            journal_seq: r.read_u64()?,
            correlation: read_value(r, 0)?,
            consumed: r.read_bool()?,
        });
    }

    let eff_len = r.read_len()?;
    let mut effects = Vec::with_capacity(eff_len);
    for _ in 0..eff_len {
        effects.push(EffectLedgerEntry {
            commit_seq: r.read_u64()?,
            effect_id: r.read_string()?,
            state: read_effect_receipt_state(r)?,
            compensation_closed: r.read_bool()?,
        });
    }

    let root = if r.read_bool()? {
        Some(read_occurrence(r)?)
    } else {
        None
    };
    let workflow_outcome = if r.read_bool()? {
        Some(read_terminal_outcome(r)?)
    } else {
        None
    };
    let cancel_requested = r.read_bool()?;

    let pk_len = r.read_len()?;
    let mut processed_keys = BTreeMap::new();
    for _ in 0..pk_len {
        let k = r.read_string()?;
        let seq = r.read_u64()?;
        if processed_keys.insert(k.clone(), seq).is_some() {
            return Err(CodecError::new(
                "codec_duplicate_field",
                format!("duplicate processed_key {k:?}"),
            ));
        }
    }

    let rd_len = r.read_len()?;
    let mut recorded_decisions = Vec::with_capacity(rd_len);
    for _ in 0..rd_len {
        recorded_decisions.push(RecordedDecision {
            event_key: r.read_string()?,
            journal_seq: r.read_u64()?,
            payload: read_event_payload(r)?,
        });
    }

    Ok(ReferenceSemanticState {
        run,
        journal_head_seq,
        processed_journal_seq,
        instances,
        values,
        mailbox,
        effects,
        root,
        workflow_outcome,
        cancel_requested,
        processed_keys,
        recorded_decisions,
    })
}

fn write_instance(w: &mut FrameWriter, inst: &ComputationInstanceState) -> Result<(), CodecError> {
    write_occurrence(w, &inst.occurrence)?;
    w.write_str(inst.lifecycle.as_str());
    match inst.latched_forward_outcome {
        None => w.write_bool(false),
        Some(o) => {
            w.write_bool(true);
            write_terminal_outcome(w, o);
        }
    }
    match &inst.parent {
        None => w.write_bool(false),
        Some(p) => {
            w.write_bool(true);
            write_occurrence(w, p)?;
        }
    }
    w.write_u64(inst.created_seq);
    w.write_bool(inst.cancel_requested);
    write_opt_string(w, inst.failure_type.as_deref());
    write_instance_kind(w, &inst.kind)
}

fn read_instance(r: &mut FrameReader<'_>) -> Result<ComputationInstanceState, CodecError> {
    let occurrence = read_occurrence(r)?;
    let lifecycle = match r.read_str()? {
        "active" => LifecyclePhase::Active,
        "completing" => LifecyclePhase::Completing,
        "terminal" => LifecyclePhase::Terminal,
        other => {
            return Err(CodecError::new(
                "codec_unknown_variant",
                format!("unknown LifecyclePhase {other:?}"),
            ));
        }
    };
    let latched_forward_outcome = if r.read_bool()? {
        Some(read_terminal_outcome(r)?)
    } else {
        None
    };
    let parent = if r.read_bool()? {
        Some(read_occurrence(r)?)
    } else {
        None
    };
    let created_seq = r.read_u64()?;
    let cancel_requested = r.read_bool()?;
    let failure_type = read_opt_string(r)?;
    let kind = read_instance_kind(r)?;
    Ok(ComputationInstanceState {
        occurrence,
        lifecycle,
        latched_forward_outcome,
        parent,
        created_seq,
        cancel_requested,
        failure_type,
        kind,
    })
}

fn write_instance_kind(w: &mut FrameWriter, kind: &InstanceKind) -> Result<(), CodecError> {
    match kind {
        InstanceKind::Invoke(s) => {
            w.write_str("Invoke");
            w.write_str(match s.phase {
                InvocationPhase::Preparing => "Preparing",
                InvocationPhase::WaitingObligations => "WaitingObligations",
                InvocationPhase::Ready => "Ready",
                InvocationPhase::Attempting => "Attempting",
                InvocationPhase::RetryWait => "RetryWait",
                InvocationPhase::RecoveryBlocked => "RecoveryBlocked",
                InvocationPhase::Terminal => "Terminal",
            });
            w.write_len(s.attempts.len())?;
            for &(ord, phase) in &s.attempts {
                w.write_u32(ord);
                w.write_str(match phase {
                    AttemptPhase::ScheduleRequested => "ScheduleRequested",
                    AttemptPhase::Started => "Started",
                    AttemptPhase::CancelRequested => "CancelRequested",
                    AttemptPhase::Terminal => "Terminal",
                });
            }
            w.write_bool(s.preparation_requested);
            w.write_u32(s.recovery_closed_through);
            write_opt_u32(w, s.recovery_pending_attempt);
        }
        InstanceKind::Await(s) => {
            w.write_str("Await");
            w.write_bool(s.armed);
        }
        InstanceKind::CallSubflow(s) => {
            w.write_str("CallSubflow");
            w.write_str(match s.phase {
                ChildPhase::StartRequested => "StartRequested",
                ChildPhase::Started => "Started",
                ChildPhase::CancelRequested => "CancelRequested",
                ChildPhase::Terminal => "Terminal",
            });
            write_opt_string(w, s.child_run.as_deref());
            w.write_str(&s.requested_slot);
            w.write_bool(s.start_requested);
        }
        InstanceKind::Sequence(s) => {
            w.write_str("Sequence");
            w.write_u64(u64::try_from(s.next_child).unwrap_or(u64::MAX));
        }
        InstanceKind::Select(s) => {
            w.write_str("Select");
            write_opt_u32(w, s.chosen);
        }
        InstanceKind::Parallel(s) => {
            w.write_str("Parallel");
            w.write_len(s.started.len())?;
            for &b in &s.started {
                w.write_u32(b);
            }
            w.write_bool(s.fail_fast_latched);
        }
        InstanceKind::Race(s) => {
            w.write_str("Race");
            write_opt_u32(w, s.winner);
            w.write_bool(s.cancellation_requested);
        }
        InstanceKind::Iterate(s) => {
            w.write_str("Iterate");
            write_opt_value(w, s.source_snapshot.as_ref())?;
            w.write_u64(s.next_index);
            w.write_len(s.guard_history.len())?;
            for &(idx, proceed) in &s.guard_history {
                w.write_u64(idx);
                w.write_bool(proceed);
            }
            w.write_len(s.active.len())?;
            for &idx in &s.active {
                w.write_u64(idx);
            }
            w.write_len(s.retired.len())?;
            for &idx in &s.retired {
                w.write_u64(idx);
            }
            match s.failure_latched {
                None => w.write_bool(false),
                Some(o) => {
                    w.write_bool(true);
                    write_terminal_outcome(w, o);
                }
            }
        }
        InstanceKind::Retry(s) => {
            w.write_str("Retry");
            w.write_u32(s.occurrences_started);
            w.write_bool(s.awaiting_timer);
            w.write_bool(s.decision_made);
        }
        InstanceKind::Timeout(s) => {
            w.write_str("Timeout");
            w.write_str(&s.timer_slot);
            w.write_bool(s.timer_won);
        }
        InstanceKind::Handle(s) => {
            w.write_str("Handle");
            write_opt_u32(w, s.matched);
            match &s.handler_occurrence {
                None => w.write_bool(false),
                Some(occ) => {
                    w.write_bool(true);
                    write_occurrence(w, occ)?;
                }
            }
        }
        InstanceKind::Scope => {
            w.write_str("Scope");
        }
        InstanceKind::CompensationScope(s) => {
            w.write_str("CompensationScope");
            w.write_str(match s.phase {
                CompensationPhase::Forward => "Forward",
                CompensationPhase::StoppingForward => "StoppingForward",
                CompensationPhase::Compensating => "Compensating",
                CompensationPhase::RecoveryBlocked => "RecoveryBlocked",
            });
            w.write_len(s.ledger.len())?;
            for entry in &s.ledger {
                w.write_u64(entry.commit_seq);
                w.write_str(&entry.effect_id);
                w.write_bool(entry.needs_reconciliation);
                w.write_bool(entry.closed);
            }
            match s.forward_outcome {
                None => w.write_bool(false),
                Some(o) => {
                    w.write_bool(true);
                    write_terminal_outcome(w, o);
                }
            }
        }
    }
    Ok(())
}

fn read_instance_kind(r: &mut FrameReader<'_>) -> Result<InstanceKind, CodecError> {
    match r.read_str()? {
        "Invoke" => {
            let phase = match r.read_str()? {
                "Preparing" => InvocationPhase::Preparing,
                "WaitingObligations" => InvocationPhase::WaitingObligations,
                "Ready" => InvocationPhase::Ready,
                "Attempting" => InvocationPhase::Attempting,
                "RetryWait" => InvocationPhase::RetryWait,
                "RecoveryBlocked" => InvocationPhase::RecoveryBlocked,
                "Terminal" => InvocationPhase::Terminal,
                other => {
                    return Err(CodecError::new(
                        "codec_unknown_variant",
                        format!("unknown InvocationPhase {other:?}"),
                    ));
                }
            };
            let len = r.read_len()?;
            let mut attempts = Vec::with_capacity(len);
            for _ in 0..len {
                let ord = r.read_u32()?;
                let ap = match r.read_str()? {
                    "ScheduleRequested" => AttemptPhase::ScheduleRequested,
                    "Started" => AttemptPhase::Started,
                    "CancelRequested" => AttemptPhase::CancelRequested,
                    "Terminal" => AttemptPhase::Terminal,
                    other => {
                        return Err(CodecError::new(
                            "codec_unknown_variant",
                            format!("unknown AttemptPhase {other:?}"),
                        ));
                    }
                };
                attempts.push((ord, ap));
            }
            Ok(InstanceKind::Invoke(InvocationState {
                phase,
                attempts,
                preparation_requested: r.read_bool()?,
                recovery_closed_through: r.read_u32()?,
                recovery_pending_attempt: read_opt_u32(r)?,
            }))
        }
        "Await" => Ok(InstanceKind::Await(AwaitState {
            armed: r.read_bool()?,
        })),
        "CallSubflow" => {
            let phase = match r.read_str()? {
                "StartRequested" => ChildPhase::StartRequested,
                "Started" => ChildPhase::Started,
                "CancelRequested" => ChildPhase::CancelRequested,
                "Terminal" => ChildPhase::Terminal,
                other => {
                    return Err(CodecError::new(
                        "codec_unknown_variant",
                        format!("unknown ChildPhase {other:?}"),
                    ));
                }
            };
            Ok(InstanceKind::CallSubflow(CallSubflowState {
                phase,
                child_run: read_opt_string(r)?,
                requested_slot: r.read_string()?,
                start_requested: r.read_bool()?,
            }))
        }
        "Sequence" => {
            let next_child = usize::try_from(r.read_u64()?).map_err(|_| {
                CodecError::new("codec_invalid_type", "Sequence next_child overflow")
            })?;
            Ok(InstanceKind::Sequence(SequenceState { next_child }))
        }
        "Select" => Ok(InstanceKind::Select(SelectState {
            chosen: read_opt_u32(r)?,
        })),
        "Parallel" => {
            let len = r.read_len()?;
            let mut started = Vec::with_capacity(len);
            for _ in 0..len {
                started.push(r.read_u32()?);
            }
            Ok(InstanceKind::Parallel(ParallelState {
                started,
                fail_fast_latched: r.read_bool()?,
            }))
        }
        "Race" => Ok(InstanceKind::Race(RaceState {
            winner: read_opt_u32(r)?,
            cancellation_requested: r.read_bool()?,
        })),
        "Iterate" => {
            let source_snapshot = read_opt_value(r)?;
            let next_index = r.read_u64()?;
            let gh_len = r.read_len()?;
            let mut guard_history = Vec::with_capacity(gh_len);
            for _ in 0..gh_len {
                guard_history.push((r.read_u64()?, r.read_bool()?));
            }
            let act_len = r.read_len()?;
            let mut active = Vec::with_capacity(act_len);
            for _ in 0..act_len {
                active.push(r.read_u64()?);
            }
            let ret_len = r.read_len()?;
            let mut retired = Vec::with_capacity(ret_len);
            for _ in 0..ret_len {
                retired.push(r.read_u64()?);
            }
            let failure_latched = if r.read_bool()? {
                Some(read_terminal_outcome(r)?)
            } else {
                None
            };
            Ok(InstanceKind::Iterate(IterateState {
                source_snapshot,
                next_index,
                guard_history,
                active,
                retired,
                failure_latched,
            }))
        }
        "Retry" => Ok(InstanceKind::Retry(RetryState {
            occurrences_started: r.read_u32()?,
            awaiting_timer: r.read_bool()?,
            decision_made: r.read_bool()?,
        })),
        "Timeout" => Ok(InstanceKind::Timeout(TimeoutState {
            timer_slot: r.read_string()?,
            timer_won: r.read_bool()?,
        })),
        "Handle" => {
            let matched = read_opt_u32(r)?;
            let handler_occurrence = if r.read_bool()? {
                Some(read_occurrence(r)?)
            } else {
                None
            };
            Ok(InstanceKind::Handle(HandleState {
                matched,
                handler_occurrence,
            }))
        }
        "Scope" => Ok(InstanceKind::Scope),
        "CompensationScope" => {
            let phase = match r.read_str()? {
                "Forward" => CompensationPhase::Forward,
                "StoppingForward" => CompensationPhase::StoppingForward,
                "Compensating" => CompensationPhase::Compensating,
                "RecoveryBlocked" => CompensationPhase::RecoveryBlocked,
                other => {
                    return Err(CodecError::new(
                        "codec_unknown_variant",
                        format!("unknown CompensationPhase {other:?}"),
                    ));
                }
            };
            let len = r.read_len()?;
            let mut ledger = Vec::with_capacity(len);
            for _ in 0..len {
                ledger.push(CompensationEntry {
                    commit_seq: r.read_u64()?,
                    effect_id: r.read_string()?,
                    needs_reconciliation: r.read_bool()?,
                    closed: r.read_bool()?,
                });
            }
            let forward_outcome = if r.read_bool()? {
                Some(read_terminal_outcome(r)?)
            } else {
                None
            };
            Ok(InstanceKind::CompensationScope(CompensationState {
                phase,
                ledger,
                forward_outcome,
            }))
        }
        other => Err(CodecError::new(
            "codec_unknown_variant",
            format!("unknown InstanceKind {other:?}"),
        )),
    }
}
