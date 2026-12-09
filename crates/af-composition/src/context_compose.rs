//! Experimental composable context, prompt binding, and memory snapshots.
//!
//! These are authoring-time and INVOKE-time transforms over admitted strings.
//! They lower through the existing `context` / `prompt` / `tool` kinds onto
//! `INVOKE`. They are not a fourteenth opcode, not a native record, not a
//! journal event, and not a durable memory store.
//!
//! A JSON object string is refused. The model receives the instantiated string
//! on the existing `in` or `context` port. That port is what
//! [`crate::adapter::ModelRequest`] copies. Nothing here reads another
//! session's mutable scratchpad.

use crate::error::CompositionError;
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Scope token for evidence. Not a hash domain.
pub const CONTEXT_COMPOSE_SCOPE: &str = "experimental-context-compose";
/// Exact prefix of the versioned internal Context Envelope. Not a wire ABI.
pub const CONTEXT_ENVELOPE_VERSION: &str = "AFCTX1";
/// Maximum bytes accepted by the experimental envelope parser.
pub const MAX_CONTEXT_ENCODED_BYTES: usize = 1_048_576;
/// Maximum segments in one envelope.
pub const MAX_CONTEXT_SEGMENTS: usize = 1024;
/// Maximum bytes in one behavior configuration.
pub const MAX_CONTEXT_CONFIG_BYTES: usize = 65_536;
/// Maximum `k=v` pairs in one admitted field string.
pub const MAX_CONTEXT_PAIRS: usize = 256;

/// Closed source kinds a user may name. An unnamed source is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextSourceKind {
    /// A declared run parameter.
    RunInput,
    /// A module-local binding, not an outer slot.
    ModuleLocal,
    /// A loop carry slot the user named.
    LoopCarry,
    /// A filtered conversation snapshot, not the live session buffer.
    Conversation,
    /// An admitted immutable memory snapshot.
    MemorySnapshot,
    /// A tool observation already bound on a port.
    ToolObservation,
    /// A prompt template output.
    Prompt,
    /// A prior model context string bound on a port.
    ModelContext,
}

impl ContextSourceKind {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RunInput => "run_input",
            Self::ModuleLocal => "module_local",
            Self::LoopCarry => "loop_carry",
            Self::Conversation => "conversation",
            Self::MemorySnapshot => "memory_snapshot",
            Self::ToolObservation => "tool_observation",
            Self::Prompt => "prompt",
            Self::ModelContext => "model_context",
        }
    }

    pub fn parse(token: &str) -> Result<Self, CompositionError> {
        match token {
            "run_input" => Ok(Self::RunInput),
            "module_local" => Ok(Self::ModuleLocal),
            "loop_carry" => Ok(Self::LoopCarry),
            "conversation" => Ok(Self::Conversation),
            "memory_snapshot" => Ok(Self::MemorySnapshot),
            "tool_observation" => Ok(Self::ToolObservation),
            "prompt" => Ok(Self::Prompt),
            "model_context" => Ok(Self::ModelContext),
            other => Err(CompositionError::new(
                "context_source_rejected",
                format!("source {other} is not an explicit context source"),
            )),
        }
    }
}

/// How a byte cap is applied. Segments are dropped whole; a single oversized
/// segment is refused rather than sliced mid-field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimPolicy {
    /// Drop oldest segments until the remainder fits.
    DropOldest,
    /// Refuse the assembly.
    Fail,
}

/// Exact-segment dedup. Not a semantic embedding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DedupPolicy {
    /// Keep every segment.
    None,
    /// Keep the first identical encoded segment.
    Exact,
}

/// What to do when a requested field is absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingPolicy {
    /// Refuse.
    Fail,
    /// Omit the field.
    Empty,
    /// Insert this explicit default. Not an implicit store read.
    Default(String),
}

/// One explicit segment. The body is an admitted string, not a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSegment {
    /// Declared source kind.
    pub source: ContextSourceKind,
    /// User-declared reference, such as a port or snapshot key.
    pub reference: String,
    /// Optional message role. Empty means the segment has no role.
    pub role: String,
    /// Admitted payload.
    pub body: String,
}

/// Selection and window rules applied after sources are ordered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectPolicy {
    /// Field names to keep inside `k=v` bodies. Empty keeps the body.
    pub fields: Vec<String>,
    /// Roles to keep. Empty keeps every role.
    pub roles: Vec<String>,
    /// Newest N segments. `None` keeps all.
    pub window: Option<usize>,
    /// Maximum retained body bytes.
    pub max_bytes: Option<usize>,
    /// Independent cap for the final AFCTX1 UTF-8 bytes. This is still not a
    /// complete ModelRequest budget.
    pub max_encoded_bytes: Option<usize>,
    /// Byte-cap policy.
    pub trim: TrimPolicy,
    /// Dedup policy.
    pub dedup: DedupPolicy,
    /// Missing-field policy.
    pub missing: MissingPolicy,
}

impl Default for SelectPolicy {
    fn default() -> Self {
        Self {
            fields: Vec::new(),
            roles: Vec::new(),
            window: None,
            max_bytes: None,
            max_encoded_bytes: None,
            trim: TrimPolicy::DropOldest,
            dedup: DedupPolicy::None,
            missing: MissingPolicy::Fail,
        }
    }
}

/// Evidence that the assembled string is an admitted string, not a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextBinding {
    /// `kind:reference` for every retained segment, in assembly order.
    pub sources: Vec<String>,
    /// SHA-256 of the model-facing string.
    pub digest: String,
    /// Segments removed by window, role, dedup, or byte trim.
    pub trimmed: usize,
    /// Stable identities of omitted sources, in omission order.
    pub omitted_sources: Vec<String>,
    /// Encoding of the model-facing string.
    pub encoding: &'static str,
    /// Sum of retained payload body bytes before envelope escaping.
    pub body_bytes: usize,
    /// Final AFCTX1 UTF-8 bytes.
    pub encoded_bytes: usize,
    /// Explicit non-claim: neither body nor envelope bytes are a full request.
    pub budget_scope: &'static str,
}

/// Orders, filters, windows, and trims explicit segments.
///
/// # Errors
/// [`CompositionError`] for an unknown source, a missing required field, or a
/// byte cap that cannot be met without slicing a field.
pub fn compose(
    segments: &[ContextSegment],
    policy: &SelectPolicy,
) -> Result<(String, ContextBinding), CompositionError> {
    let mut kept = Vec::new();
    let mut trimmed = 0usize;
    let mut omitted_sources = Vec::new();
    for segment in segments {
        let identity = format!("{}:{}", segment.source.as_str(), segment.reference);
        if !policy.roles.is_empty() && !policy.roles.iter().any(|role| role == &segment.role) {
            trimmed += 1;
            omitted_sources.push(identity);
            continue;
        }
        if let Some(body) = select_body(&segment.body, &policy.fields, &policy.missing)? {
            kept.push(ContextSegment {
                body,
                ..segment.clone()
            });
        } else {
            trimmed += 1;
            omitted_sources.push(identity);
        }
    }
    if policy.dedup == DedupPolicy::Exact {
        let mut seen = BTreeSet::new();
        let before = kept.len();
        let mut unique = Vec::new();
        for segment in kept {
            if seen.insert(encode_segment(&segment)) {
                unique.push(segment);
            } else {
                omitted_sources.push(format!("{}:{}", segment.source.as_str(), segment.reference));
            }
        }
        trimmed += before - unique.len();
        kept = unique;
    }
    if let Some(window) = policy.window {
        if kept.len() > window {
            let drop = kept.len() - window;
            for removed in kept.drain(0..drop) {
                omitted_sources.push(format!("{}:{}", removed.source.as_str(), removed.reference));
            }
            trimmed += drop;
        }
    }
    if let Some(max_bytes) = policy.max_bytes {
        let mut used = kept.iter().map(|segment| segment.body.len()).sum::<usize>();
        while used > max_bytes && !kept.is_empty() {
            if policy.trim == TrimPolicy::Fail || kept.len() == 1 {
                return Err(CompositionError::new(
                    "context_byte_cap",
                    format!("assembled context body is {used} bytes; cap is {max_bytes}"),
                ));
            }
            let removed = kept.remove(0);
            used -= removed.body.len();
            omitted_sources.push(format!("{}:{}", removed.source.as_str(), removed.reference));
            trimmed += 1;
        }
    }
    let encoded_cap = policy
        .max_encoded_bytes
        .unwrap_or(MAX_CONTEXT_ENCODED_BYTES)
        .min(MAX_CONTEXT_ENCODED_BYTES);
    let mut text = encode_envelope(&kept);
    while text.len() > encoded_cap && !kept.is_empty() {
        if policy.trim == TrimPolicy::Fail || kept.len() == 1 {
            return Err(CompositionError::new(
                "context_encoded_byte_cap",
                format!(
                    "encoded context is {} bytes; cap is {encoded_cap}",
                    text.len()
                ),
            ));
        }
        let removed = kept.remove(0);
        omitted_sources.push(format!("{}:{}", removed.source.as_str(), removed.reference));
        trimmed += 1;
        text = encode_envelope(&kept);
    }
    let body_bytes = kept.iter().map(|segment| segment.body.len()).sum();
    let binding = ContextBinding {
        sources: kept
            .iter()
            .map(|segment| format!("{}:{}", segment.source.as_str(), segment.reference))
            .collect(),
        digest: digest_hex(text.as_bytes()),
        trimmed,
        omitted_sources,
        encoding: "AFCTX1_JSON_UTF8",
        body_bytes,
        encoded_bytes: text.len(),
        budget_scope: "BODY_AND_AFCTX1_BYTES_NOT_FULL_MODEL_REQUEST",
    };
    Ok((text, binding))
}

fn select_body(
    body: &str,
    fields: &[String],
    missing: &MissingPolicy,
) -> Result<Option<String>, CompositionError> {
    if fields.is_empty() {
        return Ok(Some(body.to_owned()));
    }
    refuse_json_object(body)?;
    let pairs = parse_pairs(body)?;
    let mut kept = Vec::new();
    for field in fields {
        match pairs.iter().find(|(key, _)| key == field) {
            Some((_, value)) => kept.push(format!("{field}={value}")),
            None => match missing {
                MissingPolicy::Fail => {
                    return Err(CompositionError::new(
                        "context_field_missing",
                        format!("field {field} is not in the admitted string"),
                    ));
                }
                MissingPolicy::Empty => {}
                MissingPolicy::Default(value) => kept.push(format!("{field}={value}")),
            },
        }
    }
    if kept.is_empty() {
        Ok(None)
    } else {
        Ok(Some(kept.join("&")))
    }
}

/// Parses the exact AFCTX1 envelope. Every other string, including text with
/// `src=` inside it, is one ordinary segment of the declared default source.
/// The legacy percent/tag grammar is not silently reinterpreted.
pub fn parse_segments(
    text: &str,
    default_source: ContextSourceKind,
    default_ref: &str,
    default_role: &str,
) -> Result<Vec<ContextSegment>, CompositionError> {
    if text.len() > MAX_CONTEXT_ENCODED_BYTES {
        return Err(CompositionError::new(
            "context_encoded_byte_cap",
            "context input exceeds the AFCTX1 parser byte bound",
        ));
    }
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if !text.starts_with(CONTEXT_ENVELOPE_VERSION) {
        return Ok(vec![ContextSegment {
            source: default_source,
            reference: default_ref.to_owned(),
            role: default_role.to_owned(),
            body: text.to_owned(),
        }]);
    }
    let json_text = text
        .strip_prefix(CONTEXT_ENVELOPE_VERSION)
        .and_then(|rest| rest.strip_prefix('\n'))
        .ok_or_else(|| {
            CompositionError::new(
                "context_envelope_rejected",
                "the AFCTX1 marker must be followed by one canonical JSON envelope",
            )
        })?;
    let value: Value = serde_json::from_str(json_text)
        .map_err(|error| CompositionError::new("context_envelope_rejected", error.to_string()))?;
    let object = context_exact_object(&value, &["version", "segments"])?;
    if object.get("version").and_then(Value::as_u64) != Some(1) {
        return Err(CompositionError::new(
            "context_envelope_rejected",
            "AFCTX1 requires version=1",
        ));
    }
    let rows = object
        .get("segments")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CompositionError::new("context_envelope_rejected", "segments must be an array")
        })?;
    if rows.len() > MAX_CONTEXT_SEGMENTS {
        return Err(CompositionError::new(
            "context_segment_cap",
            "context envelope exceeds the segment bound",
        ));
    }
    let mut segments = Vec::with_capacity(rows.len());
    for row in rows {
        let object = context_exact_object(row, &["source", "reference", "role", "body"])?;
        let source =
            ContextSourceKind::parse(object.get("source").and_then(Value::as_str).unwrap_or(""))?;
        let reference = required_context_string(object, "reference")?;
        if reference.is_empty() {
            return Err(CompositionError::new(
                "context_envelope_rejected",
                "a typed source reference must not be empty",
            ));
        }
        segments.push(ContextSegment {
            source,
            reference,
            role: required_context_string(object, "role")?,
            body: required_context_string(object, "body")?,
        });
    }
    if encode_envelope(&segments) != text {
        return Err(CompositionError::new(
            "context_envelope_rejected",
            "noncanonical, duplicate, reordered, or unknown envelope fields are refused",
        ));
    }
    Ok(segments)
}

fn segment_json(segment: &ContextSegment) -> Value {
    json!({
        "source": segment.source.as_str(),
        "reference": segment.reference,
        "role": segment.role,
        "body": segment.body,
    })
}

fn encode_segment(segment: &ContextSegment) -> String {
    segment_json(segment).to_string()
}

fn encode_envelope(segments: &[ContextSegment]) -> String {
    format!(
        "{CONTEXT_ENVELOPE_VERSION}\n{}",
        json!({
            "version": 1,
            "segments": segments.iter().map(segment_json).collect::<Vec<_>>(),
        })
    )
}

fn context_exact_object<'a>(
    value: &'a Value,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new("context_envelope_rejected", "expected an exact object")
    })?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(CompositionError::new(
            "context_envelope_rejected",
            "missing or unknown envelope fields are refused",
        ));
    }
    Ok(object)
}

fn required_context_string(
    object: &Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            CompositionError::new(
                "context_envelope_rejected",
                format!("{key} must be a string"),
            )
        })
}

/// Exact internal snapshot encoding. Legacy unversioned snapshots are refused.
pub const MEMORY_SNAPSHOT_ENCODING_VERSION: &str = "AFMEM1";
/// Maximum UTF-8 bytes in one admitted experimental snapshot.
pub const MAX_MEMORY_SNAPSHOT_BYTES: usize = 1_048_576;
/// Maximum declared entry capacity.
pub const MAX_MEMORY_SNAPSHOT_ENTRIES: usize = 4096;

/// Full experimental snapshot identity. The content digest remains available,
/// but is never a substitute for this complete binding.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SnapshotIdentity {
    /// Stable identity shared by versions of one source/scope asset.
    pub snapshot_id: String,
    /// Exact source token.
    pub source: String,
    /// Exact version, never `latest`.
    pub version: String,
    /// Authorized scope.
    pub scope: String,
    /// Maximum entry count.
    pub capacity: usize,
    /// Exact internal encoding token.
    pub encoding_version: String,
    /// Digest of key-sorted, length-prefixed entries.
    pub content_digest: String,
    /// Digest over every field above.
    pub identity_digest: String,
}

impl SnapshotIdentity {
    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "snapshot_id": self.snapshot_id,
            "source": self.source,
            "version": self.version,
            "scope": self.scope,
            "capacity": self.capacity,
            "encoding_version": self.encoding_version,
            "content_digest": self.content_digest,
            "identity_digest": self.identity_digest,
        })
    }
}

/// An immutable snapshot value admitted through an existing string run input.
/// The public fields are an authoring projection; trusted reads still require
/// the expected full [`SnapshotIdentity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemorySnapshot {
    /// Explicit source token, usually `run_input`.
    pub source: String,
    /// Exact version. `latest` is refused.
    pub version: String,
    /// Scope the snapshot may be read under.
    pub scope: String,
    /// Maximum entry count.
    pub capacity: usize,
    /// Content digest only; use [`Self::identity`] for admission binding.
    pub digest: String,
    /// Key-sorted entries.
    pub entries: BTreeMap<String, String>,
}

impl MemorySnapshot {
    /// Complete identity bound by trusted reads and proposal acceptance.
    #[must_use]
    pub fn identity(&self) -> SnapshotIdentity {
        let snapshot_id = snapshot_id(&self.source, &self.scope);
        let mut identity = SnapshotIdentity {
            snapshot_id,
            source: self.source.clone(),
            version: self.version.clone(),
            scope: self.scope.clone(),
            capacity: self.capacity,
            encoding_version: MEMORY_SNAPSHOT_ENCODING_VERSION.to_owned(),
            content_digest: self.digest.clone(),
            identity_digest: String::new(),
        };
        identity.identity_digest = identity_digest(&identity);
        identity
    }
}

/// Full immutable AFMEM1 snapshot evidence for the versioned Session projection.
#[must_use]
pub fn snapshot_to_value(snapshot: &MemorySnapshot) -> Value {
    json!({
        "source": snapshot.source,
        "version": snapshot.version,
        "scope": snapshot.scope,
        "capacity": snapshot.capacity,
        "digest": snapshot.digest,
        "entries": snapshot.entries,
    })
}

/// Strictly parses a full immutable AFMEM1 snapshot used by the authorized
/// AgentSession projection. The content digest is recomputed, never trusted.
pub fn snapshot_from_value(value: &Value) -> Result<MemorySnapshot, CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new("memory_snapshot_rejected", "snapshot must be an object")
    })?;
    let required = [
        "source", "version", "scope", "capacity", "digest", "entries",
    ];
    if object.keys().map(String::as_str).collect::<BTreeSet<_>>() != required.into_iter().collect()
    {
        return Err(CompositionError::new(
            "memory_snapshot_rejected",
            "snapshot fields are missing or unknown",
        ));
    }
    let text = |name: &str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                CompositionError::new("memory_snapshot_rejected", format!("{name} must be string"))
            })
    };
    let capacity = object
        .get("capacity")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| {
            CompositionError::new("memory_snapshot_rejected", "capacity must be usize")
        })?;
    let entries = object
        .get("entries")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            CompositionError::new("memory_snapshot_rejected", "entries must be an object")
        })?
        .iter()
        .map(|(key, value)| {
            value
                .as_str()
                .map(|value| (key.clone(), value.to_owned()))
                .ok_or_else(|| {
                    CompositionError::new("memory_snapshot_rejected", "entry must be a string")
                })
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let snapshot = seal_snapshot(
        &text("source")?,
        &text("version")?,
        &text("scope")?,
        capacity,
        entries,
    )?;
    if snapshot.digest != text("digest")? {
        return Err(CompositionError::new(
            "memory_snapshot_rejected",
            "snapshot content digest mismatch",
        ));
    }
    Ok(snapshot)
}

/// Seals entries and computes both content and full identity bindings.
pub fn seal_snapshot(
    source: &str,
    version: &str,
    scope: &str,
    capacity: usize,
    entries: BTreeMap<String, String>,
) -> Result<MemorySnapshot, CompositionError> {
    if version.is_empty() || version == "latest" || scope.is_empty() || source.is_empty() {
        return Err(CompositionError::new(
            "memory_snapshot_rejected",
            "snapshot source, version, and scope must be exact",
        ));
    }
    if capacity > MAX_MEMORY_SNAPSHOT_ENTRIES || entries.len() > capacity {
        return Err(CompositionError::new(
            "memory_snapshot_capacity",
            format!(
                "snapshot has {} entries; capacity is {capacity}; maximum capacity is {MAX_MEMORY_SNAPSHOT_ENTRIES}",
                entries.len()
            ),
        ));
    }
    for key in entries.keys() {
        if key.is_empty() || key.contains('\0') {
            return Err(CompositionError::new(
                "memory_snapshot_rejected",
                format!("snapshot key {key:?} is not an exact nonempty string"),
            ));
        }
    }
    let snapshot = MemorySnapshot {
        source: source.to_owned(),
        version: version.to_owned(),
        scope: scope.to_owned(),
        capacity,
        digest: entry_digest(&entries),
        entries,
    };
    if snapshot_text(&snapshot).len() > MAX_MEMORY_SNAPSHOT_BYTES {
        return Err(CompositionError::new(
            "memory_snapshot_capacity",
            "snapshot exceeds the AFMEM1 byte bound",
        ));
    }
    Ok(snapshot)
}

/// Renders canonical AFMEM1 JSON with an unambiguous version prefix.
#[must_use]
pub fn snapshot_text(snapshot: &MemorySnapshot) -> String {
    let identity = snapshot.identity();
    format!(
        "{MEMORY_SNAPSHOT_ENCODING_VERSION}\n{}",
        json!({
            "snapshot_id": identity.snapshot_id,
            "source": snapshot.source,
            "version": snapshot.version,
            "scope": snapshot.scope,
            "capacity": snapshot.capacity,
            "encoding_version": MEMORY_SNAPSHOT_ENCODING_VERSION,
            "content_digest": snapshot.digest,
            "identity_digest": identity.identity_digest,
            "entries": snapshot.entries.iter().map(|(key, value)| json!({
                "key": key, "value": value,
            })).collect::<Vec<_>>(),
        })
    )
}

/// Admits a self-consistent AFMEM1 snapshot under an explicit scope. Trusted
/// component reads additionally use [`admit_snapshot_identity`].
pub fn admit_snapshot(
    text: &str,
    expected_scope: Option<&str>,
) -> Result<MemorySnapshot, CompositionError> {
    if text.len() > MAX_MEMORY_SNAPSHOT_BYTES {
        return Err(CompositionError::new(
            "memory_snapshot_capacity",
            "snapshot exceeds the AFMEM1 parser byte bound",
        ));
    }
    let json_text = text
        .strip_prefix(MEMORY_SNAPSHOT_ENCODING_VERSION)
        .and_then(|rest| rest.strip_prefix('\n'))
        .ok_or_else(|| {
            CompositionError::new(
                "memory_snapshot_encoding_rejected",
                "legacy or unknown snapshot encodings are not reinterpreted; AFMEM1 is required",
            )
        })?;
    let value: Value = serde_json::from_str(json_text)
        .map_err(|error| CompositionError::new("memory_snapshot_rejected", error.to_string()))?;
    let object = snapshot_exact_object(
        &value,
        &[
            "snapshot_id",
            "source",
            "version",
            "scope",
            "capacity",
            "encoding_version",
            "content_digest",
            "identity_digest",
            "entries",
        ],
    )?;
    let source = snapshot_string(object, "source")?;
    let version = snapshot_string(object, "version")?;
    let scope = snapshot_string(object, "scope")?;
    let claimed_id = snapshot_string(object, "snapshot_id")?;
    let claimed_content = snapshot_string(object, "content_digest")?;
    let claimed_identity = snapshot_string(object, "identity_digest")?;
    if snapshot_string(object, "encoding_version")? != MEMORY_SNAPSHOT_ENCODING_VERSION {
        return Err(CompositionError::new(
            "memory_snapshot_encoding_rejected",
            "snapshot encoding version is not AFMEM1",
        ));
    }
    let capacity = object
        .get("capacity")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| {
            CompositionError::new("memory_snapshot_rejected", "capacity must fit usize")
        })?;
    let rows = object
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CompositionError::new("memory_snapshot_rejected", "entries must be an array")
        })?;
    let mut entries = BTreeMap::new();
    for row in rows {
        let row = snapshot_exact_object(row, &["key", "value"])?;
        let key = snapshot_string(row, "key")?;
        let entry = snapshot_string(row, "value")?;
        if entries.insert(key.clone(), entry).is_some() {
            return Err(CompositionError::new(
                "memory_snapshot_rejected",
                format!("snapshot key {key} is duplicated"),
            ));
        }
    }
    let snapshot = seal_snapshot(&source, &version, &scope, capacity, entries)?;
    if snapshot.digest != claimed_content
        || snapshot.identity().snapshot_id != claimed_id
        || snapshot.identity().identity_digest != claimed_identity
    {
        return Err(CompositionError::new(
            "memory_snapshot_replaced",
            "snapshot content or metadata does not match its full identity",
        ));
    }
    if snapshot_text(&snapshot) != text {
        return Err(CompositionError::new(
            "memory_snapshot_rejected",
            "snapshot JSON is noncanonical, duplicated, reordered, or unknown",
        ));
    }
    let expected_scope = expected_scope.ok_or_else(|| {
        CompositionError::new(
            "memory_scope_rejected",
            "an explicit authorized scope is required; omission never admits every scope",
        )
    })?;
    if snapshot.scope != expected_scope {
        return Err(CompositionError::new(
            "memory_scope_rejected",
            format!(
                "snapshot scope {} is not the required scope {expected_scope}",
                snapshot.scope
            ),
        ));
    }
    Ok(snapshot)
}

/// Admits only the exact immutable identity authorized by a sealed component.
pub fn admit_snapshot_identity(
    text: &str,
    expected: &SnapshotIdentity,
    authorized_scope: &str,
) -> Result<MemorySnapshot, CompositionError> {
    if expected.scope != authorized_scope {
        return Err(CompositionError::new(
            "memory_scope_rejected",
            "the expected identity and authorized scope disagree",
        ));
    }
    let snapshot = admit_snapshot(text, Some(authorized_scope))?;
    if snapshot.identity() != *expected {
        return Err(CompositionError::new(
            "memory_snapshot_replaced",
            "snapshot identity differs from the compiled admission binding",
        ));
    }
    Ok(snapshot)
}

/// Admits the exact full identity digest pinned in a sealed component config.
pub fn admit_snapshot_digest(
    text: &str,
    expected_identity_digest: &str,
    authorized_scope: &str,
) -> Result<MemorySnapshot, CompositionError> {
    let snapshot = admit_snapshot(text, Some(authorized_scope))?;
    if snapshot.identity().identity_digest != expected_identity_digest {
        return Err(CompositionError::new(
            "memory_snapshot_replaced",
            "snapshot full identity digest differs from the compiled admission binding",
        ));
    }
    Ok(snapshot)
}

fn snapshot_exact_object<'a>(
    value: &'a Value,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "memory_snapshot_rejected",
            "expected an exact snapshot object",
        )
    })?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(CompositionError::new(
            "memory_snapshot_rejected",
            "snapshot has missing or unknown fields",
        ));
    }
    Ok(object)
}

fn snapshot_string(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            CompositionError::new(
                "memory_snapshot_rejected",
                format!("{key} must be a string"),
            )
        })
}

fn snapshot_id(source: &str, scope: &str) -> String {
    digest_fields(&[source.as_bytes(), scope.as_bytes()])
}

fn identity_digest(identity: &SnapshotIdentity) -> String {
    digest_fields(&[
        identity.snapshot_id.as_bytes(),
        identity.source.as_bytes(),
        identity.version.as_bytes(),
        identity.scope.as_bytes(),
        identity.capacity.to_string().as_bytes(),
        identity.encoding_version.as_bytes(),
        identity.content_digest.as_bytes(),
    ])
}

fn digest_fields(fields: &[&[u8]]) -> String {
    let mut bytes = Vec::new();
    for field in fields {
        bytes.extend_from_slice(&u64::try_from(field.len()).unwrap_or(u64::MAX).to_le_bytes());
        bytes.extend_from_slice(field);
    }
    digest_hex(&bytes)
}

/// Reads one exact key.
///
/// # Errors
/// [`CompositionError`] when the key is absent.
pub fn read_key<'a>(snapshot: &'a MemorySnapshot, key: &str) -> Result<&'a str, CompositionError> {
    snapshot
        .entries
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| {
            CompositionError::new(
                "memory_key_missing",
                format!("snapshot key {key} is not present"),
            )
        })
}

/// Reads an explicit key list, in the requested order.
///
/// # Errors
/// [`CompositionError`] when a requested key is absent.
pub fn read_keys(snapshot: &MemorySnapshot, keys: &[String]) -> Result<String, CompositionError> {
    let mut parts = Vec::new();
    for key in keys {
        parts.push(format!("{key}={}", read_key(snapshot, key)?));
    }
    Ok(parts.join("&"))
}

/// Last `limit` keys in sorted order. This is a key window, not a vector search.
#[must_use]
pub fn window_entries(snapshot: &MemorySnapshot, limit: usize) -> Vec<(&str, &str)> {
    let skip = snapshot.entries.len().saturating_sub(limit);
    snapshot
        .entries
        .iter()
        .skip(skip)
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
}

fn entry_digest(entries: &BTreeMap<String, String>) -> String {
    let fields = entries
        .iter()
        .flat_map(|(key, value)| [key.as_bytes(), value.as_bytes()])
        .collect::<Vec<_>>();
    digest_fields(&fields)
}

/// Exact internal proposal encoding. A proposal is never a committed fact.
pub const MEMORY_PROPOSAL_ENCODING_VERSION: &str = "AFPROP1";

/// A read-only invocation result proposing one explicit snapshot transition.
/// `accepted` is always false on the wire-like authoring string; user resolution
/// lives only in [`MemoryProposalBook`], not in model output or the Journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryProposal {
    /// Proposed key.
    pub key: String,
    /// Proposed value.
    pub value: String,
    /// Scope the next snapshot would use.
    pub scope: String,
    /// Always false on emission and parsing.
    pub accepted: bool,
    /// Stable digest of key/value/scope/target/next version.
    pub proposal_id: String,
    /// Exact old snapshot identity required for acceptance.
    pub target: Option<SnapshotIdentity>,
    /// Explicit distinct next version.
    pub next_version: Option<String>,
    /// Source run bound from an actual run report.
    pub source_run: Option<String>,
    /// Source reducer occurrence bound from an actual output/invocation.
    pub source_occurrence: Option<String>,
}

impl MemoryProposal {
    /// Full source-bound identity used by session/UI proposal handles.
    #[must_use]
    pub fn binding_id(&self) -> String {
        resolution_id(self)
    }

    /// Stable read-only evidence row. `accepted` never comes from model text.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": MEMORY_PROPOSAL_ENCODING_VERSION,
            "binding_id": self.binding_id(),
            "proposal_id": self.proposal_id,
            "key": self.key,
            "value": self.value,
            "scope": self.scope,
            "accepted": false,
            "target": self.target.as_ref().map(SnapshotIdentity::to_json),
            "next_version": self.next_version,
            "source_run": self.source_run,
            "source_occurrence": self.source_occurrence,
        })
    }
}

/// Creates a legacy unbound authoring proposal. It cannot enter the trusted
/// resolution book until bound to a target and actual invocation.
pub fn propose(key: &str, value: &str, scope: &str) -> Result<MemoryProposal, CompositionError> {
    validate_proposal_key_scope(key, scope)?;
    let mut proposal = MemoryProposal {
        key: key.to_owned(),
        value: value.to_owned(),
        scope: scope.to_owned(),
        accepted: false,
        proposal_id: String::new(),
        target: None,
        next_version: None,
        source_run: None,
        source_occurrence: None,
    };
    proposal.proposal_id = proposal_digest(&proposal);
    Ok(proposal)
}

/// Creates a target-bound proposal with an explicit new version.
pub fn propose_snapshot(
    base: &MemorySnapshot,
    key: &str,
    value: &str,
    next_version: &str,
) -> Result<MemoryProposal, CompositionError> {
    validate_proposal_key_scope(key, &base.scope)?;
    validate_next_version(base, next_version)?;
    let mut proposal = MemoryProposal {
        key: key.to_owned(),
        value: value.to_owned(),
        scope: base.scope.clone(),
        accepted: false,
        proposal_id: String::new(),
        target: Some(base.identity()),
        next_version: Some(next_version.to_owned()),
        source_run: None,
        source_occurrence: None,
    };
    proposal.proposal_id = proposal_digest(&proposal);
    Ok(proposal)
}

fn validate_proposal_key_scope(key: &str, scope: &str) -> Result<(), CompositionError> {
    if key.is_empty() || key.contains('\0') || scope.is_empty() {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "a proposal needs an exact nonempty key and scope",
        ));
    }
    Ok(())
}

fn validate_next_version(
    base: &MemorySnapshot,
    next_version: &str,
) -> Result<(), CompositionError> {
    if next_version.is_empty() || next_version == "latest" || next_version == base.version {
        return Err(CompositionError::new(
            "memory_proposal_conflict",
            "accepted content requires an exact version distinct from the base",
        ));
    }
    Ok(())
}

/// Renders canonical AFPROP1 JSON. The model cannot emit `accepted=true`.
#[must_use]
pub fn proposal_text(proposal: &MemoryProposal) -> String {
    format!(
        "{MEMORY_PROPOSAL_ENCODING_VERSION}\n{}",
        proposal_json(proposal)
    )
}

fn proposal_json(proposal: &MemoryProposal) -> Value {
    json!({
        "kind": "memory_proposal",
        "accepted": false,
        "proposal_id": proposal.proposal_id,
        "key": proposal.key,
        "value": proposal.value,
        "scope": proposal.scope,
        "target": proposal.target.as_ref().map(SnapshotIdentity::to_json),
        "next_version": proposal.next_version,
        "source_run": proposal.source_run,
        "source_occurrence": proposal.source_occurrence,
    })
}

/// Parses only canonical, unaccepted AFPROP1 proposals.
pub fn parse_proposal(text: &str) -> Result<MemoryProposal, CompositionError> {
    if text.len() > MAX_MEMORY_SNAPSHOT_BYTES {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "proposal exceeds the parser byte bound",
        ));
    }
    let json_text = text
        .strip_prefix(MEMORY_PROPOSAL_ENCODING_VERSION)
        .and_then(|rest| rest.strip_prefix('\n'))
        .ok_or_else(|| {
            CompositionError::new(
                "memory_proposal_rejected",
                "AFPROP1 is required; legacy proposals are not reinterpreted",
            )
        })?;
    let value: Value = serde_json::from_str(json_text)
        .map_err(|error| CompositionError::new("memory_proposal_rejected", error.to_string()))?;
    let object = proposal_exact_object(
        &value,
        &[
            "kind",
            "accepted",
            "proposal_id",
            "key",
            "value",
            "scope",
            "target",
            "next_version",
            "source_run",
            "source_occurrence",
        ],
    )?;
    if object.get("kind").and_then(Value::as_str) != Some("memory_proposal")
        || object.get("accepted").and_then(Value::as_bool) != Some(false)
    {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "only an unaccepted memory_proposal can be parsed",
        ));
    }
    let target = match object.get("target") {
        Some(Value::Null) => None,
        Some(value) => Some(parse_snapshot_identity(value)?),
        None => {
            return Err(CompositionError::new(
                "memory_proposal_rejected",
                "target missing",
            ));
        }
    };
    let proposal = MemoryProposal {
        key: proposal_string(object, "key")?,
        value: proposal_string(object, "value")?,
        scope: proposal_string(object, "scope")?,
        accepted: false,
        proposal_id: proposal_string(object, "proposal_id")?,
        target,
        next_version: proposal_optional_string(object, "next_version")?,
        source_run: proposal_optional_string(object, "source_run")?,
        source_occurrence: proposal_optional_string(object, "source_occurrence")?,
    };
    validate_proposal_key_scope(&proposal.key, &proposal.scope)?;
    if proposal.source_run.is_some() != proposal.source_occurrence.is_some()
        || proposal.target.is_none() != proposal.next_version.is_none()
        || proposal
            .target
            .as_ref()
            .is_some_and(|target| target.scope != proposal.scope)
        || proposal.proposal_id != proposal_digest(&proposal)
        || proposal_text(&proposal) != text
    {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "proposal identity, binding, or canonical encoding is invalid",
        ));
    }
    Ok(proposal)
}

/// Strictly restores one source-bound, still-unaccepted Proposal projection.
/// This never resolves the proposal or creates a new Memory version.
pub fn proposal_from_value(value: &Value) -> Result<MemoryProposal, CompositionError> {
    let object = proposal_exact_object(
        value,
        &[
            "schema",
            "binding_id",
            "proposal_id",
            "key",
            "value",
            "scope",
            "accepted",
            "target",
            "next_version",
            "source_run",
            "source_occurrence",
        ],
    )?;
    if object.get("schema").and_then(Value::as_str) != Some(MEMORY_PROPOSAL_ENCODING_VERSION)
        || object.get("accepted").and_then(Value::as_bool) != Some(false)
    {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "Proposal restore requires unaccepted AFPROP1 material",
        ));
    }
    let text = |name: &str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                CompositionError::new("memory_proposal_rejected", format!("{name} must be string"))
            })
    };
    let optional = |name: &str| match object.get(name) {
        Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().map(str::to_owned).map(Some).ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", format!("{name} must be string"))
        }),
        None => Err(CompositionError::new(
            "memory_proposal_rejected",
            "missing optional field",
        )),
    };
    let target = match object.get("target") {
        Some(Value::Null) | None => None,
        Some(value) => Some(parse_snapshot_identity(value)?),
    };
    let proposal = MemoryProposal {
        key: text("key")?,
        value: text("value")?,
        scope: text("scope")?,
        accepted: false,
        proposal_id: text("proposal_id")?,
        target,
        next_version: optional("next_version")?,
        source_run: optional("source_run")?,
        source_occurrence: optional("source_occurrence")?,
    };
    if proposal.proposal_id != proposal_digest(&proposal)
        || proposal.binding_id() != text("binding_id")?
    {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "Proposal identity/binding digest mismatch",
        ));
    }
    Ok(proposal)
}

/// Binds a proposal from an ownership-valid formal bound output.
pub fn bind_proposal_output(
    report: &crate::execute::RunReport,
    output: &crate::execute::BoundOutput,
) -> Result<MemoryProposal, CompositionError> {
    if !report.outputs.iter().any(|candidate| candidate == output) {
        return Err(CompositionError::new(
            "memory_proposal_conflict",
            "bound output does not belong to the claimed source run",
        ));
    }
    bind_proposal_text(&output.value, &report.run_id, &output.occurrence)
}

/// Binds the explicitly read-only invocation result when formal workflow output
/// ownership is blocked. This is not a Journal commit or output-scope bypass.
pub fn bind_proposal_invocation(
    report: &crate::execute::RunReport,
    node_id: &str,
    occurrence: &str,
) -> Result<MemoryProposal, CompositionError> {
    let invocation = report
        .invocations
        .iter()
        .find(|call| call.node_id == node_id && call.occurrence == occurrence)
        .ok_or_else(|| {
            CompositionError::new(
                "memory_proposal_rejected",
                "the claimed source run/node/occurrence is not an observed invocation",
            )
        })?;
    let text = invocation.handler_output.as_deref().ok_or_else(|| {
        CompositionError::new(
            "memory_proposal_rejected",
            "invocation has no proposal output",
        )
    })?;
    bind_proposal_text(text, &report.run_id, occurrence)
}

fn bind_proposal_text(
    text: &str,
    run_id: &str,
    occurrence: &str,
) -> Result<MemoryProposal, CompositionError> {
    if run_id.is_empty() || occurrence.is_empty() {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "proposal provenance requires a run and occurrence",
        ));
    }
    let mut proposal = parse_proposal(text)?;
    if proposal
        .source_run
        .as_deref()
        .is_some_and(|run| run != run_id)
        || proposal
            .source_occurrence
            .as_deref()
            .is_some_and(|value| value != occurrence)
    {
        return Err(CompositionError::new(
            "memory_proposal_conflict",
            "proposal is already bound to a different run or occurrence",
        ));
    }
    proposal.source_run = Some(run_id.to_owned());
    proposal.source_occurrence = Some(occurrence.to_owned());
    Ok(proposal)
}

/// User decision. A model action has no way to construct a book resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalDecision {
    /// Create the explicitly proposed next immutable snapshot.
    Accept,
    /// Record rejection without changing Memory.
    Reject,
}

/// Successful resolution outcome. Conflicts are errors and create no record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalResolutionStatus {
    /// First acceptance.
    Accepted,
    /// First rejection.
    Rejected,
    /// Idempotent repeat of the identical decision; no new application.
    Duplicate,
}

/// One resolution and the immutable snapshot selected for a later run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalResolution {
    /// Accepted, rejected, or duplicate.
    pub status: ProposalResolutionStatus,
    /// Unchanged base after rejection; new immutable snapshot after acceptance.
    pub snapshot: MemorySnapshot,
    /// Full stable proposal identity, including source run and occurrence.
    pub resolution_id: String,
}

/// Stored decision evidence. Not a Runtime Journal event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalResolutionRecord {
    /// `accepted` or `rejected`.
    pub decision: &'static str,
    /// Original target identity.
    pub base: SnapshotIdentity,
    /// Result identity (base itself for rejection).
    pub result: SnapshotIdentity,
}

/// Experimental authoring-asset manager for snapshots and proposal decisions.
#[derive(Debug, Clone, Default)]
pub struct MemoryProposalBook {
    snapshots: BTreeMap<(String, String), MemorySnapshot>,
    resolutions: BTreeMap<String, ProposalResolutionRecord>,
}

impl MemoryProposalBook {
    /// Registers an immutable asset. Same id/version with different full
    /// identity is a conflict, never a silent replacement.
    pub fn register_snapshot(&mut self, snapshot: &MemorySnapshot) -> Result<(), CompositionError> {
        let identity = snapshot.identity();
        let key = (identity.snapshot_id.clone(), identity.version.clone());
        if let Some(existing) = self.snapshots.get(&key) {
            if existing.identity() != identity {
                return Err(CompositionError::new(
                    "memory_snapshot_conflict",
                    "same snapshot id/version cannot name different content or metadata",
                ));
            }
        } else {
            self.snapshots.insert(key, snapshot.clone());
        }
        Ok(())
    }

    /// Returns a registered exact version for read-only authoring inspection.
    #[must_use]
    pub fn snapshot(&self, snapshot_id: &str, version: &str) -> Option<&MemorySnapshot> {
        self.snapshots
            .get(&(snapshot_id.to_owned(), version.to_owned()))
    }

    /// Read-only resolution evidence.
    #[must_use]
    pub fn resolution(&self, proposal: &MemoryProposal) -> Option<&ProposalResolutionRecord> {
        self.resolutions.get(&resolution_id(proposal))
    }

    /// Returns true when `ancestor` reaches `descendant` through zero or more
    /// accepted proposal resolutions recorded in this book.
    #[must_use]
    pub fn is_ancestor(&self, ancestor: &SnapshotIdentity, descendant: &SnapshotIdentity) -> bool {
        if ancestor == descendant {
            return true;
        }
        let mut frontier = vec![ancestor.clone()];
        let mut visited = BTreeSet::new();
        visited.insert(ancestor.identity_digest.clone());
        let cap = self.resolutions.len().saturating_add(1);
        for _ in 0..cap {
            let mut next = Vec::new();
            for node in &frontier {
                for record in self.resolutions.values() {
                    if record.decision == "accepted" && record.base == *node {
                        if record.result == *descendant {
                            return true;
                        }
                        if visited.insert(record.result.identity_digest.clone()) {
                            next.push(record.result.clone());
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        false
    }

    /// Monotonically merges `incoming` into `self` without losing confirmed
    /// snapshots or rolling back resolved proposals. Conflicting material for
    /// the same `(snapshot_id, version)` or `resolution_id` is rejected.
    pub fn merge_monotonic(&self, incoming: &Self) -> Result<Self, CompositionError> {
        let mut merged = self.clone();
        for snapshot in incoming.snapshots.values() {
            merged.register_snapshot(snapshot)?;
        }
        for (id, record) in &incoming.resolutions {
            if let Some(existing) = merged.resolutions.get(id) {
                if existing != record {
                    return Err(CompositionError::new(
                        "shared_environment_proposal_conflict",
                        format!(
                            "Proposal resolution {id} conflicts with existing confirmed decision"
                        ),
                    ));
                }
            } else {
                merged.resolutions.insert(id.clone(), record.clone());
            }
        }
        Ok(merged)
    }

    /// Versioned, non-executing projection of all known snapshots and decisions.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": "agentflow.memory-proposal-book.experimental",
            "version": 1,
            "snapshots": self.snapshots.values().map(snapshot_to_value).collect::<Vec<_>>(),
            "resolutions": self.resolutions.iter().map(|(id, record)| json!({
                "resolution_id": id,
                "decision": record.decision,
                "base": record.base.to_json(),
                "result": record.result.to_json(),
            })).collect::<Vec<_>>(),
        })
    }

    /// Restores decisions without calling the acceptance path. Every referenced
    /// base/result Snapshot must already exist with the identical full identity.
    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", "ProposalBook must be an object")
        })?;
        if object.keys().map(String::as_str).collect::<BTreeSet<_>>()
            != ["schema", "version", "snapshots", "resolutions"]
                .into_iter()
                .collect()
            || value["schema"] != "agentflow.memory-proposal-book.experimental"
            || value["version"] != 1
        {
            return Err(CompositionError::new(
                "memory_proposal_rejected",
                "unknown ProposalBook schema or fields",
            ));
        }
        let mut book = Self::default();
        for snapshot in value["snapshots"].as_array().ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", "snapshots must be an array")
        })? {
            book.register_snapshot(&snapshot_from_value(snapshot)?)?;
        }
        for row in value["resolutions"].as_array().ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", "resolutions must be an array")
        })? {
            let resolution_id = row["resolution_id"]
                .as_str()
                .ok_or_else(|| {
                    CompositionError::new("memory_proposal_rejected", "missing resolution_id")
                })?
                .to_owned();
            let decision = match row["decision"].as_str() {
                Some("accepted") => "accepted",
                Some("rejected") => "rejected",
                _ => {
                    return Err(CompositionError::new(
                        "memory_proposal_rejected",
                        "invalid Proposal decision",
                    ));
                }
            };
            let base = parse_snapshot_identity(&row["base"])?;
            let result = parse_snapshot_identity(&row["result"])?;
            if (decision == "rejected" && base != result)
                || (decision == "accepted" && base == result)
            {
                return Err(CompositionError::new(
                    "memory_proposal_rejected",
                    "Proposal decision/base/result identity mismatch",
                ));
            }
            for identity in [&base, &result] {
                let snapshot = book
                    .snapshot(&identity.snapshot_id, &identity.version)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "memory_snapshot_conflict",
                            "resolution references an unknown Snapshot",
                        )
                    })?;
                if snapshot.identity() != *identity {
                    return Err(CompositionError::new(
                        "memory_snapshot_conflict",
                        "resolution Snapshot identity mismatch",
                    ));
                }
            }
            if book
                .resolutions
                .insert(
                    resolution_id,
                    ProposalResolutionRecord {
                        decision,
                        base,
                        result,
                    },
                )
                .is_some()
            {
                return Err(CompositionError::new(
                    "memory_proposal_conflict",
                    "duplicate resolution identity",
                ));
            }
        }
        Ok(book)
    }

    /// Computes the snapshot an acceptance would produce, without mutating
    /// anything. Callers use this to validate external invariants (such as an
    /// asset-handle conflict) *before* [`Self::resolve`] commits, so a failed
    /// acceptance leaves no resolution record and no new snapshot version.
    ///
    /// # Errors
    /// [`CompositionError`] the same acceptance-path errors [`Self::resolve`]
    /// would raise.
    pub fn preview_accepted_snapshot(
        &self,
        base: &MemorySnapshot,
        proposal: &MemoryProposal,
    ) -> Result<MemorySnapshot, CompositionError> {
        let next_version = proposal.next_version.as_deref().ok_or_else(|| {
            CompositionError::new(
                "memory_proposal_rejected",
                "acceptance requires an explicit next version",
            )
        })?;
        apply_proposal(base, proposal, next_version)
    }

    /// Applies one explicit user decision atomically. Wrong run/occurrence,
    /// stale target, rejected-then-accepted, and version/content conflicts are
    /// refused. Repeating the same decision never creates another version.
    pub fn resolve(
        &mut self,
        base: &MemorySnapshot,
        proposal: &MemoryProposal,
        decision: ProposalDecision,
    ) -> Result<ProposalResolution, CompositionError> {
        if proposal.accepted
            || proposal.source_run.is_none()
            || proposal.source_occurrence.is_none()
        {
            return Err(CompositionError::new(
                "memory_proposal_rejected",
                "trusted resolution requires unaccepted model output bound to run and occurrence",
            ));
        }
        let target = proposal.target.as_ref().ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", "proposal target is required")
        })?;
        let resolution_id = resolution_id(proposal);
        let decision_token = match decision {
            ProposalDecision::Accept => "accepted",
            ProposalDecision::Reject => "rejected",
        };
        if let Some(existing) = self.resolutions.get(&resolution_id) {
            if existing.decision != decision_token || existing.base != *target {
                return Err(CompositionError::new(
                    "memory_proposal_conflict",
                    "the same proposal cannot receive a conflicting second decision",
                ));
            }
            let snapshot = self
                .snapshots
                .get(&(
                    existing.result.snapshot_id.clone(),
                    existing.result.version.clone(),
                ))
                .cloned()
                .ok_or_else(|| {
                    CompositionError::new(
                        "memory_snapshot_conflict",
                        "resolution result asset is missing",
                    )
                })?;
            return Ok(ProposalResolution {
                status: ProposalResolutionStatus::Duplicate,
                snapshot,
                resolution_id,
            });
        }
        if base.identity() != *target {
            return Err(CompositionError::new(
                "memory_proposal_conflict",
                "proposal target does not match the supplied old snapshot identity",
            ));
        }
        self.register_snapshot(base)?;
        let next = match decision {
            ProposalDecision::Reject => base.clone(),
            ProposalDecision::Accept => {
                let next_version = proposal.next_version.as_deref().ok_or_else(|| {
                    CompositionError::new(
                        "memory_proposal_rejected",
                        "acceptance requires an explicit next version",
                    )
                })?;
                apply_proposal(base, proposal, next_version)?
            }
        };
        self.register_snapshot(&next)?;
        let record = ProposalResolutionRecord {
            decision: decision_token,
            base: target.clone(),
            result: next.identity(),
        };
        self.resolutions.insert(resolution_id.clone(), record);
        Ok(ProposalResolution {
            status: match decision {
                ProposalDecision::Accept => ProposalResolutionStatus::Accepted,
                ProposalDecision::Reject => ProposalResolutionStatus::Rejected,
            },
            snapshot: next,
            resolution_id,
        })
    }
}

fn apply_proposal(
    base: &MemorySnapshot,
    proposal: &MemoryProposal,
    next_version: &str,
) -> Result<MemorySnapshot, CompositionError> {
    if proposal.scope != base.scope {
        return Err(CompositionError::new(
            "memory_scope_rejected",
            "a proposal cannot be accepted into a different scope",
        ));
    }
    validate_next_version(base, next_version)?;
    let mut entries = base.entries.clone();
    entries.insert(proposal.key.clone(), proposal.value.clone());
    seal_snapshot(
        &base.source,
        next_version,
        &base.scope,
        base.capacity,
        entries,
    )
}

/// Compatibility helper for Round15 unbound authoring assets. Trusted Round16
/// closure uses [`MemoryProposalBook::resolve`] with actual run provenance.
pub fn accept_proposal(
    base: &MemorySnapshot,
    proposal: &MemoryProposal,
    accept: bool,
) -> Result<MemorySnapshot, CompositionError> {
    if !accept {
        return Ok(base.clone());
    }
    let next_version = proposal.next_version.clone().unwrap_or_else(|| {
        base.version
            .parse::<u64>()
            .ok()
            .and_then(|version| version.checked_add(1))
            .map_or_else(
                || format!("{}-next", base.version),
                |version| version.to_string(),
            )
    });
    apply_proposal(base, proposal, &next_version)
}

fn resolution_id(proposal: &MemoryProposal) -> String {
    digest_fields(&[
        proposal.source_run.as_deref().unwrap_or("").as_bytes(),
        proposal
            .source_occurrence
            .as_deref()
            .unwrap_or("")
            .as_bytes(),
        proposal.proposal_id.as_bytes(),
    ])
}

fn proposal_digest(proposal: &MemoryProposal) -> String {
    digest_fields(&[
        proposal.key.as_bytes(),
        proposal.value.as_bytes(),
        proposal.scope.as_bytes(),
        proposal
            .target
            .as_ref()
            .map(|identity| identity.identity_digest.clone())
            .unwrap_or_default()
            .as_bytes(),
        proposal.next_version.as_deref().unwrap_or("").as_bytes(),
    ])
}

fn parse_snapshot_identity(value: &Value) -> Result<SnapshotIdentity, CompositionError> {
    let object = proposal_exact_object(
        value,
        &[
            "snapshot_id",
            "source",
            "version",
            "scope",
            "capacity",
            "encoding_version",
            "content_digest",
            "identity_digest",
        ],
    )?;
    let identity = SnapshotIdentity {
        snapshot_id: proposal_string(object, "snapshot_id")?,
        source: proposal_string(object, "source")?,
        version: proposal_string(object, "version")?,
        scope: proposal_string(object, "scope")?,
        capacity: object
            .get("capacity")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| {
                CompositionError::new("memory_proposal_rejected", "target capacity is invalid")
            })?,
        encoding_version: proposal_string(object, "encoding_version")?,
        content_digest: proposal_string(object, "content_digest")?,
        identity_digest: proposal_string(object, "identity_digest")?,
    };
    if identity.encoding_version != MEMORY_SNAPSHOT_ENCODING_VERSION
        || identity.snapshot_id != snapshot_id(&identity.source, &identity.scope)
        || identity.identity_digest != identity_digest(&identity)
    {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "proposal target identity is invalid",
        ));
    }
    Ok(identity)
}

fn proposal_exact_object<'a>(
    value: &'a Value,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, CompositionError> {
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "memory_proposal_rejected",
            "expected an exact proposal object",
        )
    })?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(CompositionError::new(
            "memory_proposal_rejected",
            "proposal has missing or unknown fields",
        ));
    }
    Ok(object)
}

fn proposal_string(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            CompositionError::new(
                "memory_proposal_rejected",
                format!("{key} must be a string"),
            )
        })
}

fn proposal_optional_string(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if !value.is_empty() => Ok(Some(value.clone())),
        _ => Err(CompositionError::new(
            "memory_proposal_rejected",
            format!("{key} must be null or a nonempty string"),
        )),
    }
}

/// Typed template parameter. Not a new formal value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptType {
    /// Admitted string.
    String,
    /// Decimal int64.
    Int64,
    /// `true` or `false` only.
    Bool,
}

impl PromptType {
    fn parse(token: &str) -> Result<Self, CompositionError> {
        match token {
            "string" => Ok(Self::String),
            "int64" => Ok(Self::Int64),
            "bool" => Ok(Self::Bool),
            other => Err(CompositionError::new(
                "prompt_type_rejected",
                format!("prompt parameter type {other} is not string, int64, or bool"),
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Int64 => "int64",
            Self::Bool => "bool",
        }
    }
}

/// One declared template parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptParam {
    /// Placeholder name.
    pub name: String,
    /// Closed type.
    pub value_type: PromptType,
    /// Required parameters have no silent default.
    pub required: bool,
    /// Explicit default for an optional parameter.
    pub default_value: Option<String>,
}

/// A compiled template. The digest covers version, body, and parameter specs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptTemplate {
    /// Exact version.
    pub version: String,
    /// Template body. Placeholders are `{name}` only.
    pub body: String,
    /// Content digest.
    pub digest: String,
    /// Declared parameters.
    pub params: Vec<PromptParam>,
}

/// Compiles a `@@pt` template. Parameters are not executed and cannot name files.
///
/// # Errors
/// [`CompositionError`] for a bad header, a duplicate parameter, or an optional
/// parameter without a default.
pub fn compile_template(text: &str) -> Result<PromptTemplate, CompositionError> {
    let Some(rest) = text.strip_prefix("@@pt ") else {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            "a prompt template must start with the @@pt header",
        ));
    };
    let Some((header, body)) = rest.split_once('\n') else {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            "a prompt template needs a header line and a body",
        ));
    };
    let mut version = String::new();
    let mut params = Vec::new();
    for part in header.split_whitespace() {
        if let Some(value) = part.strip_prefix("version=") {
            value.clone_into(&mut version);
        } else if let Some(value) = part.strip_prefix("params=") {
            if value.is_empty() {
                continue;
            }
            for spec in value.split(',') {
                params.push(parse_param(spec)?);
            }
        } else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("template header field {part} is not admitted"),
            ));
        }
    }
    if version.is_empty() || version == "latest" {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            "template version must be an exact pin",
        ));
    }
    let mut names = BTreeSet::new();
    for param in &params {
        if !names.insert(param.name.clone()) {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("template parameter {} is duplicated", param.name),
            ));
        }
    }
    reject_unknown_placeholders(body, &names)?;
    let digest = template_digest(&version, body, &params);
    Ok(PromptTemplate {
        version,
        body: body.to_owned(),
        digest,
        params,
    })
}

fn parse_param(spec: &str) -> Result<PromptParam, CompositionError> {
    let mut parts = spec.split(':');
    let name = parts.next().unwrap_or("");
    let value_type = PromptType::parse(parts.next().unwrap_or(""))?;
    let presence = parts.next().unwrap_or("");
    let default_value = parts.next().map(str::to_owned);
    if parts.next().is_some() || name.is_empty() {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            format!("parameter spec {spec} is not name:type:required|optional[:default]"),
        ));
    }
    let required = match presence {
        "required" => true,
        "optional" => false,
        _ => {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("parameter {name} must be required or optional"),
            ));
        }
    };
    if !required && default_value.is_none() {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            format!("optional parameter {name} needs an explicit default"),
        ));
    }
    if required && default_value.is_some() {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            format!("required parameter {name} cannot also carry a default"),
        ));
    }
    if let Some(value) = &default_value {
        check_prompt_value(name, value_type, value)?;
    }
    Ok(PromptParam {
        name: name.to_owned(),
        value_type,
        required,
        default_value,
    })
}

/// Instantiates a template from an admitted `k=v&k=v` string.
///
/// The result is the string the model receives. It is not a record. Values are
/// substituted literally; nothing is executed and no file is opened.
///
/// # Errors
/// [`CompositionError`] for a missing parameter, a type error, a JSON object
/// passed as the parameter string, or an unknown placeholder.
pub fn instantiate_template(
    template: &PromptTemplate,
    values: &str,
) -> Result<String, CompositionError> {
    refuse_json_object(values)?;
    let supplied = if values.is_empty() {
        BTreeMap::new()
    } else {
        parse_pairs(values)?.into_iter().collect::<BTreeMap<_, _>>()
    };
    let declared: BTreeSet<_> = template
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    for key in supplied.keys() {
        if !declared.contains(key.as_str()) {
            return Err(CompositionError::new(
                "prompt_param_rejected",
                format!("parameter {key} is not declared on the template"),
            ));
        }
    }
    let mut bound = BTreeMap::new();
    for param in &template.params {
        let value = if let Some(value) = supplied.get(&param.name) {
            check_prompt_value(&param.name, param.value_type, value)?;
            value.clone()
        } else if param.required {
            return Err(CompositionError::new(
                "prompt_param_missing",
                format!("required parameter {} is missing", param.name),
            ));
        } else {
            param.default_value.clone().ok_or_else(|| {
                CompositionError::new(
                    "prompt_param_missing",
                    format!("optional parameter {} has no default", param.name),
                )
            })?
        };
        bound.insert(param.name.clone(), value);
    }
    substitute(&template.body, &bound)
}

fn check_prompt_value(
    name: &str,
    value_type: PromptType,
    value: &str,
) -> Result<(), CompositionError> {
    match value_type {
        PromptType::String => {
            if value.starts_with('{') || value.starts_with('[') {
                return Err(CompositionError::new(
                    "json_string_is_not_record",
                    format!("parameter {name} is a string, not a JSON object or array"),
                ));
            }
            Ok(())
        }
        PromptType::Int64 => {
            if value.parse::<i64>().is_err() {
                return Err(CompositionError::new(
                    "prompt_type_rejected",
                    format!("parameter {name} is not an int64"),
                ));
            }
            Ok(())
        }
        PromptType::Bool => {
            if value == "true" || value == "false" {
                Ok(())
            } else {
                Err(CompositionError::new(
                    "prompt_type_rejected",
                    format!("parameter {name} is not a bool"),
                ))
            }
        }
    }
}

fn substitute(body: &str, values: &BTreeMap<String, String>) -> Result<String, CompositionError> {
    let mut out = String::new();
    let mut rest = body;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                "a placeholder is missing its closing brace",
            ));
        };
        let name = &after[..end];
        let Some(value) = values.get(name) else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("placeholder {{{name}}} is not a declared parameter"),
            ));
        };
        out.push_str(value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn reject_unknown_placeholders(
    body: &str,
    names: &BTreeSet<String>,
) -> Result<(), CompositionError> {
    let mut rest = body;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                "a placeholder is missing its closing brace",
            ));
        };
        let name = &after[..end];
        if !names.contains(name) {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("placeholder {{{name}}} is not a declared parameter"),
            ));
        }
        rest = &after[end + 1..];
    }
    Ok(())
}

fn template_digest(version: &str, body: &str, params: &[PromptParam]) -> String {
    let mut text = format!("version={version}\n{body}\n");
    for param in params {
        writeln!(
            text,
            "{}:{}:{}:{}",
            param.name,
            param.value_type.as_str(),
            if param.required {
                "required"
            } else {
                "optional"
            },
            param.default_value.as_deref().unwrap_or("")
        )
        .expect("writing to String cannot fail");
    }
    digest_hex(text.as_bytes())
}

/// Experimental typed value used by condition checks. Not a formal `Value` type
/// and not a new wire ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateValue {
    /// Bool.
    Bool(bool),
    /// String.
    String(String),
    /// Int64.
    Int64(i64),
    /// Admitted list of the same closed set.
    List(Vec<StateValue>),
}

/// Closed condition. Arithmetic, inequality, and string-built expressions are
/// refused rather than simulated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateExpr {
    /// A literal.
    Literal(StateValue),
    /// Read one port value already parsed.
    Port(String),
    /// Equality of two typed values.
    Equals(Box<StateExpr>, Box<StateExpr>),
    /// Bool negation.
    Not(Box<StateExpr>),
    /// Bool conjunction.
    And(Box<StateExpr>, Box<StateExpr>),
    /// Bool disjunction.
    Or(Box<StateExpr>, Box<StateExpr>),
    /// Select `k=v` field. A JSON object is refused.
    Field(Box<StateExpr>, String),
    /// Select a list element by index.
    Index(Box<StateExpr>, usize),
}

/// Deterministic JSON authoring projection of the closed expression. This is
/// internal workflow syntax, not a canonical Value or wire encoding.
#[must_use]
pub fn state_expr_json(expr: &StateExpr) -> Value {
    match expr {
        StateExpr::Literal(value) => json!({"literal": state_value_json(value)}),
        StateExpr::Port(name) => json!({"port": name}),
        StateExpr::Equals(left, right) => {
            json!({"eq": [state_expr_json(left), state_expr_json(right)]})
        }
        StateExpr::Not(inner) => json!({"not": state_expr_json(inner)}),
        StateExpr::And(left, right) => {
            json!({"and": [state_expr_json(left), state_expr_json(right)]})
        }
        StateExpr::Or(left, right) => {
            json!({"or": [state_expr_json(left), state_expr_json(right)]})
        }
        StateExpr::Field(inner, name) => {
            json!({"field": {"source": state_expr_json(inner), "name": name}})
        }
        StateExpr::Index(inner, index) => {
            json!({"index": {"source": state_expr_json(inner), "offset": index}})
        }
    }
}

fn state_value_json(value: &StateValue) -> Value {
    match value {
        StateValue::Bool(value) => json!({"type": "bool", "value": value}),
        StateValue::String(value) => json!({"type": "string", "value": value}),
        StateValue::Int64(value) => json!({"type": "int64", "value": value}),
        StateValue::List(items) => json!({
            "type": "list",
            "items": items.iter().map(state_value_json).collect::<Vec<_>>(),
        }),
    }
}

/// Parses the bounded, duplicate-free JSON authoring projection. Unknown
/// fields and excessive nesting are refused rather than interpreted.
pub fn parse_state_expr_json(value: &Value) -> Result<StateExpr, CompositionError> {
    parse_state_expr_at(value, 0)
}

fn parse_state_expr_at(value: &Value, depth: usize) -> Result<StateExpr, CompositionError> {
    if depth >= 64 {
        return Err(state_expr_error("expression exceeds the 64-level bound"));
    }
    let object = value
        .as_object()
        .ok_or_else(|| state_expr_error("expression must be one exact object"))?;
    if object.len() != 1 {
        return Err(state_expr_error(
            "expression must have exactly one operator and no unknown fields",
        ));
    }
    let (operator, body) = object.iter().next().expect("length checked");
    match operator.as_str() {
        "literal" => Ok(StateExpr::Literal(parse_state_value_at(body, depth + 1)?)),
        "port" => {
            let name = body
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| state_expr_error("port must be a non-empty string"))?;
            Ok(StateExpr::Port(name.to_owned()))
        }
        "eq" | "and" | "or" => {
            let items = body
                .as_array()
                .filter(|items| items.len() == 2)
                .ok_or_else(|| state_expr_error("binary operator needs exactly two operands"))?;
            let left = parse_state_expr_at(&items[0], depth + 1)?;
            let right = parse_state_expr_at(&items[1], depth + 1)?;
            Ok(match operator.as_str() {
                "eq" => StateExpr::Equals(Box::new(left), Box::new(right)),
                "and" => StateExpr::And(Box::new(left), Box::new(right)),
                "or" => StateExpr::Or(Box::new(left), Box::new(right)),
                _ => unreachable!("matched operators"),
            })
        }
        "not" => Ok(StateExpr::Not(Box::new(parse_state_expr_at(
            body,
            depth + 1,
        )?))),
        "field" => {
            let object = exact_object(body, &["source", "name"])?;
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| state_expr_error("field name must be non-empty"))?;
            Ok(StateExpr::Field(
                Box::new(parse_state_expr_at(
                    object.get("source").expect("exact key"),
                    depth + 1,
                )?),
                name.to_owned(),
            ))
        }
        "index" => {
            let object = exact_object(body, &["source", "offset"])?;
            let offset = object
                .get("offset")
                .and_then(Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(|| state_expr_error("index offset must fit usize"))?;
            Ok(StateExpr::Index(
                Box::new(parse_state_expr_at(
                    object.get("source").expect("exact key"),
                    depth + 1,
                )?),
                offset,
            ))
        }
        _ => Err(state_expr_error("unknown expression operator")),
    }
}

fn parse_state_value_at(value: &Value, depth: usize) -> Result<StateValue, CompositionError> {
    if depth >= 64 {
        return Err(state_expr_error("literal exceeds the 64-level bound"));
    }
    let object = value
        .as_object()
        .ok_or_else(|| state_expr_error("literal must be a typed object"))?;
    let value_type = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| state_expr_error("literal needs an explicit type"))?;
    match value_type {
        "bool" => {
            exact_object(value, &["type", "value"])?;
            object
                .get("value")
                .and_then(Value::as_bool)
                .map(StateValue::Bool)
                .ok_or_else(|| state_expr_error("bool literal needs a JSON bool"))
        }
        "string" => {
            exact_object(value, &["type", "value"])?;
            object
                .get("value")
                .and_then(Value::as_str)
                .map(|value| StateValue::String(value.to_owned()))
                .ok_or_else(|| state_expr_error("string literal needs a JSON string"))
        }
        "int64" => {
            exact_object(value, &["type", "value"])?;
            object
                .get("value")
                .and_then(Value::as_i64)
                .map(StateValue::Int64)
                .ok_or_else(|| state_expr_error("int64 literal needs a JSON int64"))
        }
        "list" => {
            exact_object(value, &["type", "items"])?;
            let items = object
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| state_expr_error("list literal needs items"))?;
            if items.len() > 1024 {
                return Err(state_expr_error("list literal exceeds 1024 items"));
            }
            Ok(StateValue::List(
                items
                    .iter()
                    .map(|item| parse_state_value_at(item, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?,
            ))
        }
        _ => Err(state_expr_error(
            "literal type is not bool/string/int64/list",
        )),
    }
}

fn exact_object<'a>(
    value: &'a Value,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, CompositionError> {
    let object = value
        .as_object()
        .ok_or_else(|| state_expr_error("expected an exact object"))?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(state_expr_error(
            "object has duplicate, missing, or unknown fields",
        ));
    }
    Ok(object)
}

fn state_expr_error(message: &str) -> CompositionError {
    CompositionError::new("state_expr_rejected", message)
}

/// Evaluates one condition against already-bound port strings.
///
/// # Errors
/// [`CompositionError`] for a type error, an illegal operator, a missing field,
/// or a JSON object presented as a record.
pub fn eval_state(
    expr: &StateExpr,
    ports: &BTreeMap<String, String>,
) -> Result<StateValue, CompositionError> {
    match expr {
        StateExpr::Literal(value) => Ok(value.clone()),
        StateExpr::Port(name) => {
            let text = ports.get(name).ok_or_else(|| {
                CompositionError::new("state_port_missing", format!("port {name} is not bound"))
            })?;
            parse_state_literal(text)
        }
        StateExpr::Equals(left, right) => {
            let left = eval_state(left, ports)?;
            let right = eval_state(right, ports)?;
            if std::mem::discriminant(&left) != std::mem::discriminant(&right) {
                return Err(CompositionError::new(
                    "state_type_rejected",
                    "equality requires two values of the same closed type",
                ));
            }
            Ok(StateValue::Bool(left == right))
        }
        StateExpr::Not(inner) => match eval_state(inner, ports)? {
            StateValue::Bool(value) => Ok(StateValue::Bool(!value)),
            _ => Err(CompositionError::new(
                "state_type_rejected",
                "not requires a bool",
            )),
        },
        StateExpr::And(left, right) => Ok(StateValue::Bool(
            expect_bool(&eval_state(left, ports)?)? && expect_bool(&eval_state(right, ports)?)?,
        )),
        StateExpr::Or(left, right) => Ok(StateValue::Bool(
            expect_bool(&eval_state(left, ports)?)? || expect_bool(&eval_state(right, ports)?)?,
        )),
        StateExpr::Field(inner, field) => {
            let StateValue::String(text) = eval_state(inner, ports)? else {
                return Err(CompositionError::new(
                    "state_type_rejected",
                    "field select requires an admitted string, not a record",
                ));
            };
            refuse_json_object(&text)?;
            let pairs = parse_pairs(&text)?;
            pairs
                .into_iter()
                .find(|(key, _)| key == field)
                .map(|(_, value)| parse_state_literal(&value))
                .ok_or_else(|| {
                    CompositionError::new(
                        "state_field_missing",
                        format!("field {field} is not in the admitted string"),
                    )
                })?
        }
        StateExpr::Index(inner, index) => {
            let StateValue::List(items) = eval_state(inner, ports)? else {
                return Err(CompositionError::new(
                    "state_type_rejected",
                    "element select requires a list",
                ));
            };
            items.get(*index).cloned().ok_or_else(|| {
                CompositionError::new(
                    "state_index_rejected",
                    format!("list index {index} is outside the admitted list"),
                )
            })
        }
    }
}

fn expect_bool(value: &StateValue) -> Result<bool, CompositionError> {
    match value {
        StateValue::Bool(value) => Ok(*value),
        _ => Err(CompositionError::new(
            "state_type_rejected",
            "a bool combinator received a non-bool",
        )),
    }
}

fn parse_state_literal(text: &str) -> Result<StateValue, CompositionError> {
    refuse_json_object(text)?;
    if text == "true" {
        return Ok(StateValue::Bool(true));
    }
    if text == "false" {
        return Ok(StateValue::Bool(false));
    }
    if let Some(rest) = text.strip_prefix("list:") {
        let items = if rest.is_empty() {
            Vec::new()
        } else {
            rest.split(',')
                .map(parse_state_literal)
                .collect::<Result<Vec<_>, _>>()?
        };
        return Ok(StateValue::List(items));
    }
    if let Some(rest) = text.strip_prefix("int:") {
        let value = rest.parse::<i64>().map_err(|_| {
            CompositionError::new("state_type_rejected", "int: payload is not an int64")
        })?;
        return Ok(StateValue::Int64(value));
    }
    if text.parse::<i64>().is_ok() && text.chars().all(|ch| ch.is_ascii_digit() || ch == '-') {
        return Err(CompositionError::new(
            "state_type_rejected",
            "an int64 must be tagged int:; a bare number is not coerced",
        ));
    }
    Ok(StateValue::String(text.to_owned()))
}

/// SELECT ordinal: 1 when the bool is true, 0 when false.
///
/// # Errors
/// [`CompositionError`] when the expression is not a bool.
pub fn condition_ordinal(
    expr: &StateExpr,
    ports: &BTreeMap<String, String>,
) -> Result<i64, CompositionError> {
    match eval_state(expr, ports)? {
        StateValue::Bool(true) => Ok(1),
        StateValue::Bool(false) => Ok(0),
        _ => Err(CompositionError::new(
            "state_type_rejected",
            "a SELECT condition must be a bool; the value was not coerced",
        )),
    }
}

/// Parses the closed condition config used by the `condition` simulator.
///
/// `op=eq;type=string;literal=go` compares port `in` to the literal.
/// `op=not;inner=eq;type=string;literal=stop` negates that comparison.
/// `op=and;left=string:go;right=int64:1` compares `in` to `go` and `context`
/// to int64 `1`. Inequality and arithmetic are refused.
///
/// # Errors
/// [`CompositionError`] for an unsupported operator.
pub fn parse_condition(config: &str) -> Result<StateExpr, CompositionError> {
    let fields = config_map(config)?;
    ensure_config_keys(
        &fields,
        &["op", "type", "literal", "inner", "left", "right", "name"],
    )?;
    let op = fields.get("op").map_or("", String::as_str);
    match op {
        "eq" => Ok(eq_expr(&fields)?),
        "not" => {
            let mut inner = fields.clone();
            inner.insert(
                "op".to_owned(),
                fields.get("inner").cloned().unwrap_or_default(),
            );
            Ok(StateExpr::Not(Box::new(eq_expr(&inner)?)))
        }
        "and" | "or" => {
            let left = side_expr("in", fields.get("left").map_or("", String::as_str))?;
            let right = side_expr("context", fields.get("right").map_or("", String::as_str))?;
            if op == "and" {
                Ok(StateExpr::And(Box::new(left), Box::new(right)))
            } else {
                Ok(StateExpr::Or(Box::new(left), Box::new(right)))
            }
        }
        "field" => Ok(StateExpr::Field(
            Box::new(StateExpr::Port("in".to_owned())),
            fields.get("name").cloned().ok_or_else(|| {
                CompositionError::new("state_expr_rejected", "field select needs name=")
            })?,
        )),
        other => Err(CompositionError::new(
            "state_expr_rejected",
            format!("operator {other} is not in the closed bool/eq/not/and/or/field set"),
        )),
    }
}

fn eq_expr(fields: &BTreeMap<String, String>) -> Result<StateExpr, CompositionError> {
    let value_type = fields.get("type").map_or("", String::as_str);
    let left = StateExpr::Port("in".to_owned());
    let right = if let Some(literal) = fields.get("literal") {
        StateExpr::Literal(typed_literal(value_type, literal)?)
    } else {
        StateExpr::Port("context".to_owned())
    };
    if !matches!(value_type, "string" | "int64" | "bool") {
        return Err(CompositionError::new(
            "state_expr_rejected",
            "eq requires type=string|int64|bool",
        ));
    }
    Ok(StateExpr::Equals(Box::new(left), Box::new(right)))
}

fn side_expr(port: &str, spec: &str) -> Result<StateExpr, CompositionError> {
    let Some((value_type, literal)) = spec.split_once(':') else {
        return Err(CompositionError::new(
            "state_expr_rejected",
            "and/or side must be type:literal",
        ));
    };
    Ok(StateExpr::Equals(
        Box::new(StateExpr::Port(port.to_owned())),
        Box::new(StateExpr::Literal(typed_literal(value_type, literal)?)),
    ))
}

fn typed_literal(value_type: &str, literal: &str) -> Result<StateValue, CompositionError> {
    match value_type {
        "string" => Ok(StateValue::String(literal.to_owned())),
        "int64" => Ok(StateValue::Int64(literal.parse::<i64>().map_err(|_| {
            CompositionError::new("state_type_rejected", "int64 literal is not an int64")
        })?)),
        "bool" => match literal {
            "true" => Ok(StateValue::Bool(true)),
            "false" => Ok(StateValue::Bool(false)),
            _ => Err(CompositionError::new(
                "state_type_rejected",
                "bool literal must be true or false",
            )),
        },
        _ => Err(CompositionError::new(
            "state_expr_rejected",
            "literal type is not string, int64, or bool",
        )),
    }
}

/// Explicit transfer allow-list. Unlisted sources are omitted and named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferContract {
    /// Sources the receiver may see.
    pub allow: BTreeSet<ContextSourceKind>,
}

/// Projects segments through an allow-list. Conversation is not included unless
/// named. The omitted list is part of the result so a caller can prove a
/// reviewer did not receive it.
pub fn project_transfer(
    segments: &[ContextSegment],
    contract: &TransferContract,
) -> (Vec<ContextSegment>, Vec<String>) {
    let mut kept = Vec::new();
    let mut omitted = Vec::new();
    for segment in segments {
        if contract.allow.contains(&segment.source) {
            kept.push(segment.clone());
        } else {
            omitted.push(format!("{}:{}", segment.source.as_str(), segment.reference));
        }
    }
    (kept, omitted)
}

/// Encodes the segments a role is allowed to see. Conversation stays out unless
/// the allow-list names it. The omitted names are the proof a reviewer did not
/// receive that source.
#[must_use]
pub fn project_role_handoff(
    segments: &[ContextSegment],
    allow: &[ContextSourceKind],
) -> (String, Vec<String>) {
    let contract = TransferContract {
        allow: allow.iter().copied().collect(),
    };
    let (kept, omitted) = project_transfer(segments, &contract);
    (encode_envelope(&kept), omitted)
}

/// Historical diagnostic descriptor for the retired `loop_iterations` metric.
/// The experimental contract is not frozen; AF-B19 strengthened the budget and
/// report to exact `(full loop occurrence, iteration index)` entries. This
/// struct is retained so callers can read what the old diagnostic counted; it
/// is not the enforcement or report metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopAccountingLimit {
    /// Metric the legacy diagnostic counted.
    pub metric: &'static str,
    /// Whether guard evaluations were included.
    pub counts_guard_evaluations: bool,
    /// Whether each nested body entry was counted separately from sibling loops
    /// that reuse the same `iter.N` segment string.
    pub counts_each_nested_body_entry: bool,
    /// Whether the metric is a frozen semantic contract.
    pub frozen: bool,
}

/// Reports the historical `distinct_iter_path_segments` diagnostic: distinct
/// `iter.` path segment strings across committed occurrences. It does not
/// count guard evaluations and nested loops that reuse `iter.1` collapse to
/// one segment. The pre-dispatch loop budget and the run report no longer use
/// this metric; both count exact iteration entries under one contract.
#[must_use]
pub const fn loop_accounting_limit() -> LoopAccountingLimit {
    LoopAccountingLimit {
        metric: "distinct_iter_path_segments",
        counts_guard_evaluations: false,
        counts_each_nested_body_entry: false,
        frozen: false,
    }
}

/// Runs one experimental context behavior. The result is the string bound onto
/// the invoke output port.
///
/// # Errors
/// [`CompositionError`] for a rejected config, type, scope, or missing field.
pub fn simulate_context(
    behavior: &str,
    prefix: &str,
    input: &str,
    context: &str,
) -> Result<String, CompositionError> {
    match behavior {
        "context_source" => simulate_source(prefix, input),
        "context_window" => simulate_window(prefix, input, context),
        "context_select" | "context_merge" => simulate_select(prefix, input, context),
        "memory_read" => simulate_memory_read(prefix, input),
        "memory_propose" => simulate_propose(prefix, input, context),
        "interaction_request" => crate::interaction::simulate_interaction(prefix, input),
        "prompt_template" => {
            let template = compile_template(prefix)?;
            instantiate_template(&template, input)
        }
        "condition" | "condition_bool" => {
            let expr = parse_condition(prefix)?;
            let mut ports = BTreeMap::new();
            ports.insert("in".to_owned(), input.to_owned());
            ports.insert("context".to_owned(), context.to_owned());
            let value = eval_state(&expr, &ports)?;
            let StateValue::Bool(value) = value else {
                return Err(CompositionError::new(
                    "state_type_rejected",
                    "a condition must produce bool",
                ));
            };
            if behavior == "condition_bool" {
                Ok(if value { "true" } else { "false" }.to_owned())
            } else {
                // SELECT rejects ordinal 0. True is case 1; false is case 2.
                Ok(if value { "1" } else { "2" }.to_owned())
            }
        }
        "state_not" => match input {
            "true" => Ok("false".to_owned()),
            "false" => Ok("true".to_owned()),
            _ => Err(CompositionError::new(
                "state_type_rejected",
                "state_not requires an explicitly typed bool input",
            )),
        },
        other => Err(CompositionError::new(
            "context_behavior_rejected",
            format!("behavior {other} is not a context composition behavior"),
        )),
    }
}

fn simulate_window(prefix: &str, input: &str, context: &str) -> Result<String, CompositionError> {
    let window = prefix
        .parse::<usize>()
        .map_err(|_| CompositionError::new("context_window_rejected", "window must be a usize"))?;
    if input.starts_with(CONTEXT_ENVELOPE_VERSION) || context.starts_with(CONTEXT_ENVELOPE_VERSION)
    {
        let mut segments = parse_segments(context, ContextSourceKind::RunInput, "context", "")?;
        segments.extend(parse_segments(
            input,
            ContextSourceKind::RunInput,
            "in",
            "",
        )?);
        let policy = SelectPolicy {
            window: Some(window),
            ..SelectPolicy::default()
        };
        return Ok(compose(&segments, &policy)?.0);
    }
    // Legacy plain-text behavior remains available for old admitted strings.
    if context.is_empty() {
        Ok(input.to_owned())
    } else {
        let segments = context.split('|').collect::<Vec<_>>();
        Ok(segments[segments.len().saturating_sub(window)..].join("|"))
    }
}

fn simulate_source(prefix: &str, input: &str) -> Result<String, CompositionError> {
    let fields = config_map(prefix)?;
    ensure_config_keys(&fields, &["source", "ref", "role"])?;
    let source = ContextSourceKind::parse(fields.get("source").map_or("", String::as_str))?;
    let reference = fields.get("ref").cloned().unwrap_or_default();
    if reference.is_empty() {
        return Err(CompositionError::new(
            "context_source_rejected",
            "a context source needs an explicit ref",
        ));
    }
    let role = fields.get("role").cloned().unwrap_or_default();
    Ok(encode_envelope(&[ContextSegment {
        source,
        reference,
        role,
        body: input.to_owned(),
    }]))
}

fn simulate_select(prefix: &str, input: &str, context: &str) -> Result<String, CompositionError> {
    let fields = config_map(prefix)?;
    ensure_config_keys(
        &fields,
        &[
            "source",
            "ref",
            "role",
            "order",
            "fields",
            "roles",
            "window",
            "bytes",
            "encoded_bytes",
            "trim",
            "dedup",
            "missing",
        ],
    )?;
    let source =
        ContextSourceKind::parse(fields.get("source").map_or("run_input", String::as_str))?;
    let reference = fields
        .get("ref")
        .cloned()
        .unwrap_or_else(|| "in".to_owned());
    let role = fields.get("role").cloned().unwrap_or_default();
    let mut left = parse_segments(context, source, &reference, &role)?;
    let mut right = parse_segments(input, source, &reference, &role)?;
    let order = fields.get("order").map_or("context,in", String::as_str);
    let segments = match order {
        "context,in" => {
            left.append(&mut right);
            left
        }
        "in,context" => {
            right.append(&mut left);
            right
        }
        other => {
            return Err(CompositionError::new(
                "context_order_rejected",
                format!("order {other} is not context,in or in,context"),
            ));
        }
    };
    let policy = SelectPolicy {
        fields: split_csv(fields.get("fields").map_or("", String::as_str)),
        roles: split_csv(fields.get("roles").map_or("", String::as_str)),
        window: optional_usize(fields.get("window").map(String::as_str))?,
        max_bytes: optional_usize(fields.get("bytes").map(String::as_str))?,
        max_encoded_bytes: optional_usize(fields.get("encoded_bytes").map(String::as_str))?,
        trim: match fields.get("trim").map_or("drop_oldest", String::as_str) {
            "drop_oldest" => TrimPolicy::DropOldest,
            "fail" => TrimPolicy::Fail,
            other => {
                return Err(CompositionError::new(
                    "context_trim_rejected",
                    format!("trim {other} is not drop_oldest or fail"),
                ));
            }
        },
        dedup: match fields.get("dedup").map_or("none", String::as_str) {
            "none" => DedupPolicy::None,
            "exact" => DedupPolicy::Exact,
            other => {
                return Err(CompositionError::new(
                    "context_dedup_rejected",
                    format!("dedup {other} is not none or exact"),
                ));
            }
        },
        missing: match fields.get("missing").map_or("fail", String::as_str) {
            "fail" => MissingPolicy::Fail,
            "empty" => MissingPolicy::Empty,
            other => {
                if let Some(value) = other.strip_prefix("default:") {
                    MissingPolicy::Default(value.to_owned())
                } else {
                    return Err(CompositionError::new(
                        "context_missing_rejected",
                        format!("missing policy {other} is not fail, empty, or default:"),
                    ));
                }
            }
        },
    };
    Ok(compose(&segments, &policy)?.0)
}

fn simulate_memory_read(prefix: &str, input: &str) -> Result<String, CompositionError> {
    let fields = config_map(prefix)?;
    ensure_config_keys(&fields, &["key", "keys", "window", "scope", "identity"])?;
    let scope = fields.get("scope").ok_or_else(|| {
        CompositionError::new("memory_scope_rejected", "memory_read requires scope=")
    })?;
    let identity = fields.get("identity").ok_or_else(|| {
        CompositionError::new(
            "memory_snapshot_rejected",
            "memory_read requires the compiled full identity= binding",
        )
    })?;
    let snapshot = admit_snapshot_digest(input, identity, scope)?;
    if let Some(key) = fields.get("key") {
        return Ok(read_key(&snapshot, key)?.to_owned());
    }
    if let Some(keys) = fields.get("keys") {
        return read_keys(&snapshot, &split_csv(keys));
    }
    if let Some(window) = fields.get("window") {
        let limit = window.parse::<usize>().map_err(|_| {
            CompositionError::new("memory_window_rejected", "window is not a usize")
        })?;
        return Ok(window_entries(&snapshot, limit)
            .into_iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("&"));
    }
    Err(CompositionError::new(
        "memory_read_rejected",
        "memory_read needs key=, keys=, or window=",
    ))
}

fn simulate_propose(prefix: &str, input: &str, context: &str) -> Result<String, CompositionError> {
    let fields = config_map(prefix)?;
    ensure_config_keys(&fields, &["key", "scope", "identity", "next_version"])?;
    let key = fields.get("key").map_or("", String::as_str);
    let scope = fields.get("scope").map_or("", String::as_str);
    let identity = fields.get("identity").ok_or_else(|| {
        CompositionError::new(
            "memory_proposal_rejected",
            "memory_propose requires the target full identity= binding",
        )
    })?;
    let next_version = fields.get("next_version").ok_or_else(|| {
        CompositionError::new(
            "memory_proposal_rejected",
            "memory_propose requires an explicit next_version=",
        )
    })?;
    let base = admit_snapshot_digest(context, identity, scope)?;
    Ok(proposal_text(&propose_snapshot(
        &base,
        key,
        input,
        next_version,
    )?))
}

pub(crate) fn ensure_config_keys(
    fields: &BTreeMap<String, String>,
    allowed: &[&str],
) -> Result<(), CompositionError> {
    for key in fields.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(CompositionError::new(
                "context_config_rejected",
                format!("config field {key} is unknown for this behavior"),
            ));
        }
    }
    Ok(())
}

pub(crate) fn config_map(text: &str) -> Result<BTreeMap<String, String>, CompositionError> {
    let mut fields = BTreeMap::new();
    if text.is_empty() {
        return Ok(fields);
    }
    if text.len() > MAX_CONTEXT_CONFIG_BYTES {
        return Err(CompositionError::new(
            "context_config_rejected",
            "configuration exceeds the byte bound",
        ));
    }
    for part in text.split(';') {
        if part.is_empty() || fields.len() >= 32 {
            return Err(CompositionError::new(
                "context_config_rejected",
                "empty config fragments and more than 32 fields are refused",
            ));
        }
        let Some((key, value)) = part.split_once('=') else {
            return Err(CompositionError::new(
                "context_config_rejected",
                format!("config field {part} is not key=value"),
            ));
        };
        if key.is_empty() {
            return Err(CompositionError::new(
                "context_config_rejected",
                "config keys must be nonempty",
            ));
        }
        if fields.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(CompositionError::new(
                "context_config_rejected",
                format!("config field {key} is duplicated"),
            ));
        }
    }
    Ok(fields)
}

fn split_csv(text: &str) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split(',').map(str::to_owned).collect()
    }
}

fn optional_usize(value: Option<&str>) -> Result<Option<usize>, CompositionError> {
    match value {
        None => Ok(None),
        Some(text) => Ok(Some(text.parse::<usize>().map_err(|_| {
            CompositionError::new("context_window_rejected", "window or bytes is not a usize")
        })?)),
    }
}

fn parse_pairs(text: &str) -> Result<Vec<(String, String)>, CompositionError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.len() > MAX_CONTEXT_ENCODED_BYTES {
        return Err(CompositionError::new(
            "admitted_string_rejected",
            "field string exceeds the parser byte bound",
        ));
    }
    let mut pairs = Vec::new();
    let mut keys = BTreeSet::new();
    for part in text.split('&') {
        if part.is_empty() || pairs.len() >= MAX_CONTEXT_PAIRS {
            return Err(CompositionError::new(
                "admitted_string_rejected",
                "empty fields and excessive pair counts are refused",
            ));
        }
        let Some((key, value)) = part.split_once('=') else {
            return Err(CompositionError::new(
                "admitted_string_rejected",
                "an admitted field string must be key=value pairs",
            ));
        };
        if key.is_empty() || !keys.insert(key.to_owned()) {
            return Err(CompositionError::new(
                "admitted_string_rejected",
                format!("field {key:?} is empty or duplicated"),
            ));
        }
        pairs.push((key.to_owned(), value.to_owned()));
    }
    Ok(pairs)
}

fn refuse_json_object(text: &str) -> Result<(), CompositionError> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return Err(CompositionError::new(
            "json_string_is_not_record",
            "a JSON object or array string is not a native record",
        ));
    }
    Ok(())
}

fn digest_hex(bytes: &[u8]) -> String {
    internal_sha2(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").expect("writing to String cannot fail");
            text
        })
}
