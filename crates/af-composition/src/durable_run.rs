//! Round29 durable run store: legal local persistence of committed runtime
//! facts through the already-admitted P33–P46 durable prototype and the P43
//! sealed local store authority (INTERNAL / LOCAL_SANDBOX / NOT production).
//!
//! # What this module is
//!
//! The in-process [`crate::RunRepository`] keeps the canonical journal inside
//! the in-memory [`af_durability::DurabilityStore`]; that model explicitly has
//! no durable backend. This module wires the *committed turn boundary* of the
//! existing runtime to the only admitted local file store in this repository —
//! `af_audit_runtime::durable` — without creating a second reducer, a second
//! journal, a second fact authority, or any new wire encoding:
//!
//! * **Backend reuse.** Store creation goes through the P41 genesis
//!   admission; reopening goes through the P39/P40 protected bootstrap; every
//!   protected commit goes through the P36/P43
//!   `commit_with_local_store_authority` contract with a sealed
//!   [`VerifiedLocalStoreAuthority`]. Nothing here re-implements the commit
//!   algorithm, the disk-head CAS, the idempotency index or the pointer
//!   publication.
//! * **Fact records.** Each committed turn, run binding, checkpoint binding,
//!   authorization-consumption entry and effect entry is one
//!   `PRE_ACTION_DURABLE` record in the store's protected audit stream. The
//!   durable transaction identity is derived from the fact identity
//!   (`r29/<run>/<kind>/<ordinal>`), so the P36 index supplies durable
//!   idempotency (same identity + same material → replay of the existing
//!   commit) and conflict rejection (same identity + different material →
//!   fail closed) for free.
//! * **Recoverable, self-verifying facts.** The canonical fact material is
//!   carried as the record's evidence identity reference and its draft digest
//!   is `fact_digest(material)`; recovery recomputes the digest and refuses
//!   foreign or tampered rows (fail closed, never skipped).
//! * **No semantic authority transfer.** The durable store holds *committed
//!   fact evidence*, not a live reducer state pointer. Workflow state is
//!   never read back into the runtime from these records; recovery/replay
//!   stays the in-process `full_replay` path.
//!
//! # Explicit non-claims (unchanged from the backend's charter)
//!
//! * TEST_ONLY / LOCAL_PROTOTYPE backend: observed local persistence is not
//!   power-loss, process-abort or multi-process linearization evidence.
//! * `cross_process_execution_restore` stays **BLOCKED**: no fresh process
//!   rebuilds reducer state or resumes execution from this store.
//! * The protected append permits are TEST_ONLY registry handles; they are
//!   not production write authority.
//! * No production resource ledger exists. The consumption facts here are an
//!   experimental, store-authority-bound ledger for the local experiment only.
//! * The evidence references reuse the closed P18 evidence inventory rows as
//!   carriers for Round29 fact material; this is an internal, non-wire
//!   interpretation proven by this crate's own tests, not a registered
//!   evidence schema.

use crate::error::CompositionError;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableTransactionError, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority, classify_v1_static,
    resolve_local_store_authority,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::AuditRecordCore;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Scope token every durable status view and export carries.
pub const DURABLE_STORE_SCOPE: &str = "local_durable_run_store_r29";
/// Default Studio durable sandbox root (gitignored `target/` subtree,
/// strictly separated from authoring project assets).
pub const DURABLE_STUDIO_DEFAULT_ROOT: &str = "target/agentflow-durable-studio-r29";
/// Owner identity of every Round29 experimental sandbox.
pub const DURABLE_OWNER_IDENTITY: &str = "af-r29-durable-owner";
/// Supervisor label in writer lock records.
pub const DURABLE_SUPERVISOR: &str = "af-r29-supervisor";
/// Initial writer epoch / owner fence / authority revision of one sandbox.
pub const DURABLE_INITIAL_EPOCH: u64 = 1;
/// Restore maturity marker, embedded in every status view.
pub const CROSS_PROCESS_EXECUTION_RESTORE: &str = "BLOCKED";
/// Resource ledger maturity marker.
pub const PERSISTENT_RESOURCE_LEDGER: &str = "EXPERIMENTAL_STORE_BOUND_LOCAL_ONLY";
/// Historical real-provider consumption, conservative aggregate across
/// Rounds 24–25 (grant + overflow ledger evidence). This is a **summary**
/// provenance number, not per-request receipts.
pub const HISTORICAL_PROVIDER_CONSERVATIVE_TOTAL: u64 = 26;
/// Historical local MCP tools/call consumption (Round28 verified evidence).
pub const HISTORICAL_MCP_VERIFIED_TOTAL: u64 = 5;
/// Round28 grant remainder. Recorded provenance only; it does not authorize
/// any new call this round.
pub const ROUND28_MCP_REMAINING_NOT_AUTHORIZED: u64 = 11;

/// Canonical fact kinds recorded in the durable stream.
pub const FACT_KIND_RUN_BINDING: &str = "r29.run_binding";
/// Turn-commit fact kind.
pub const FACT_KIND_TURN_COMMIT: &str = "r29.turn_commit";
/// Checkpoint-binding fact kind.
pub const FACT_KIND_CHECKPOINT_BINDING: &str = "r29.checkpoint_binding";
/// Resource-ledger fact kind prefix (`r29.resource_<entry_kind>`).
pub const FACT_KIND_RESOURCE_PREFIX: &str = "r29.resource_";
/// Effect fact kind prefix (`r29.effect_<phase>`).
pub const FACT_KIND_EFFECT_PREFIX: &str = "r29.effect_";

/// Authorization-consumption entry kinds (the closed Round29 vocabulary).
pub const RESOURCE_KIND_GRANT: &str = "grant";
/// Batch entry kind (additional granted units bound to a grant).
pub const RESOURCE_KIND_BATCH: &str = "batch";
/// Reservation entry kind.
pub const RESOURCE_KIND_RESERVATION: &str = "reservation";
/// Actual-send entry kind.
pub const RESOURCE_KIND_SEND: &str = "send";
/// Settlement entry kind.
pub const RESOURCE_KIND_SETTLEMENT: &str = "settlement";
/// Unknown-outcome entry kind (sent, result never committed).
pub const RESOURCE_KIND_UNKNOWN: &str = "unknown";

/// Audit-stream partition identity of every Round29 fact stream.
pub const FACT_STREAM_NOTE: &str = "facts ride the fixed P41 genesis stream (boundary-p41-genesis/genesis-empty-state/retain-standard)";

// -- Round30 authoritative fact formats ------------------------------------
//
// Round30 keeps the same P33–P46 backend and the same stream, but replaces
// the Round29 pipe-joined fact materials with **length-framed** canonical
// material. Every field is encoded as `{byte-len}:{value}` and the fields are
// concatenated, so the separator-ambiguity counterexample is structurally
// impossible: the material for `a="x|b=y"` and for `a="x",b="y"` differ in
// their length prefixes. Historical Round29 digests are never rewritten; a
// store that carries no Round30 format fact is reported REFERENCE_ONLY.

/// Store-format fact kind. The first fact of every authoritative Round30
/// store; its absence marks the whole store REFERENCE_ONLY (Round29 evidence).
pub const FACT_KIND_STORE_FORMAT: &str = "r30.store_format";
/// Full committed-turn fact kind: complete envelopes with payload material,
/// decision identities, command identities and commit relations.
pub const FACT_KIND_TURN_FULL: &str = "r30.turn";
/// Checkpoint-binding fact kind v2 (binds run/epoch/turn/cursor/anchor/state).
pub const FACT_KIND_CHECKPOINT_V2: &str = "r30.checkpoint";
/// Runtime effect dispatch fact (recorded only from real dispatch evidence).
pub const FACT_KIND_EFFECT_RUNTIME_DISPATCH: &str = "r30.effect_dispatch";
/// Runtime effect receipt fact (recorded only from real completion evidence).
pub const FACT_KIND_EFFECT_RUNTIME_RECEIPT: &str = "r30.effect_receipt";
/// Format version of the Round30 fact encodings.
pub const DURABLE_FORMAT_VERSION: u64 = 1;
/// Format token of an authoritative Round30 store.
pub const DURABLE_FORMAT_AUTHORITATIVE: &str = "AUTHORITATIVE_R30";
/// Format token of a pre-Round30 (Round29) store: historical evidence only.
pub const DURABLE_FORMAT_REFERENCE_ONLY: &str = "REFERENCE_ONLY";
/// Default Studio durable sandbox root for Round30 (gitignored `target/`
/// subtree, strictly separated from authoring project assets and from the
/// Round29 sandbox).
pub const DURABLE_STUDIO_R30_ROOT: &str = "target/agentflow-durable-studio-r30";

// -- Round31 authoritative reversible formats (AF-R31-DURABLE-GRANT-001) ---
//
// Round31 keeps the same P33–P46 local backend and stream, without modifying
// any formal ABI, AFIDL, HashV1 domain, opcode, journal event, decision, or
// command closure. Historical Round29 (REFERENCE_ONLY) and Round30
// (AUTHORITATIVE_R30) stores are never rewritten or auto-upgraded.

/// Round31 owner authorization grant id.
pub const DURABLE_GRANT_R31_ID: &str = "AF-R31-DURABLE-GRANT-001";
/// Store-format fact kind for Round31 reversible recoverable stores.
pub const FACT_KIND_R31_FORMAT: &str = "r31.store_format";
/// Full historical materials + access binding fact kind (document, inputs,
/// admission digests, session/project access binding).
pub const FACT_KIND_R31_HISTORY: &str = "r31.run_history";
/// Atomic Round31 committed-turn fact (reversible envelopes, decisions, full
/// command payloads/outbox state, state_version, optional reversible checkpoint).
pub const FACT_KIND_R31_TURN: &str = "r31.turn";
/// Standalone reversible Round31 checkpoint snapshot fact.
pub const FACT_KIND_R31_CHECKPOINT: &str = "r31.checkpoint";
/// Round31 runtime effect dispatch fact bound to committed outbox command.
pub const FACT_KIND_R31_EFFECT_DISPATCH: &str = "r31.effect_dispatch";
/// Round31 runtime effect receipt fact bound to committed outbox command.
pub const FACT_KIND_R31_EFFECT_RECEIPT: &str = "r31.effect_receipt";
/// Format version of the Round31 reversible fact encodings.
pub const DURABLE_FORMAT_R31_VERSION: u64 = 2;
/// Format token of a Round31 authoritative, reversible, read-only recoverable store.
pub const DURABLE_FORMAT_R31: &str = "AUTHORITATIVE_R31_RECOVERABLE";
/// Default Studio durable sandbox root for Round31 (gitignored `target/`).
pub const DURABLE_STUDIO_R31_ROOT: &str = "target/agentflow-durable-studio-r31";

/// Length-frames one field of canonical fact material. The byte length
/// prefix makes the encoding injective over `&str` values: no choice of
/// field values that differ can produce the same framed material.
#[must_use]
pub fn frame_part(value: &str) -> String {
    format!("{}:{value}", value.len())
}

/// Parses concatenated [`frame_part`] fields. Returns `None` on any
/// truncated, overlong or malformed frame (fail closed, never best-effort).
#[must_use]
pub fn parse_frame_parts(material: &str) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    let mut rest = material;
    while !rest.is_empty() {
        let colon = rest.find(':')?;
        let len: usize = rest.get(..colon)?.parse().ok()?;
        rest = rest.get(colon + 1..)?;
        if rest.len() < len {
            return None;
        }
        let (value, tail) = rest.split_at(len);
        fields.push(value.to_owned());
        rest = tail;
    }
    Some(fields)
}

/// The framed material of a Round30 fact: a marker token followed by the
/// framed fields, itself framed once so parsing is total.
#[must_use]
pub fn framed_material(marker: &str, fields: &[String]) -> String {
    let mut all = Vec::with_capacity(fields.len() + 1);
    all.push(marker.to_owned());
    all.extend(fields.iter().cloned());
    frame_part(&all.join("\u{1}"))
}

/// Parses a [`framed_material`] back into its marker and fields.
#[must_use]
pub fn parse_framed_material(material: &str) -> Option<(String, Vec<String>)> {
    let joined = parse_frame_parts(material)?.pop()?;
    let mut parts = joined.split('\u{1}');
    let marker = parts.next()?.to_owned();
    Some((marker, parts.map(str::to_owned).collect()))
}

/// One stable internal digest over canonical fact material (non-HashV1).
#[must_use]
pub fn fact_digest(material: &str) -> String {
    frame_hash("r29.durable-fact", material.as_bytes())
        .as_hex()
        .to_string()
}

/// Process-local serializer for one run's P35 operations. Cross-process
/// exclusion remains the kernel writer guard and P36 CAS; this mutex merely
/// avoids same-process reader/writer lock stampedes between Turns and Workers.
fn r32_commit_mutex(root: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<
        std::sync::Mutex<BTreeMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    locks
        .entry(root.to_path_buf())
        .or_insert_with(|| std::sync::Arc::new(std::sync::Mutex::new(())))
        .clone()
}

/// Public lowercase-hex encoding of raw internal digest bytes (fact view and
/// audit use; not a new digest domain).
#[must_use]
pub fn bytes_digest_hex(bytes: &[u8]) -> String {
    hex_bytes(bytes)
}

/// Stable sandbox identity for one run.
#[must_use]
pub fn store_identity_for(run_id: &str) -> String {
    format!("af-r29-store-{run_id}")
}

/// The sealed binding facts a durable store must keep across reopen. These
/// are identity strings from the sealed admission plus the run-input
/// snapshot digest — the historical identities the record must keep, never
/// runtime latest values, and not a wire ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableRunBinding {
    /// Run identity (also the sandbox leaf name).
    pub run_id: String,
    /// Sealed PlanCore digest hex.
    pub plan_digest_hex: String,
    /// Semantic IR digest hex.
    pub ir_digest_hex: String,
    /// LockGraph digest hex.
    pub lock_graph_digest_hex: String,
    /// Reducer closure revision fixed at admission.
    pub reducer_revision: String,
    /// Plan semantics version fixed at admission.
    pub semantics_version: String,
    /// The workflow the run is bound to.
    pub workflow: String,
    /// Attempt budget pinned with the profile.
    pub max_task_attempts: u32,
    /// IR component-contract pins (the Adapter/Profile/Skill/Tool binding
    /// identities sealed at admission), in admission order.
    pub component_contract_pins: Vec<String>,
    /// Process-local resolution snapshot token.
    pub resolution_snapshot: String,
    /// Experimental immutable per-node invocation policy seal.
    pub invocation_policy_digest: String,
    /// Digest over the canonical run-input snapshot (`fact_digest` of
    /// `key=value` rows in sorted key order), so the recorded inputs can
    /// never be silently substituted.
    pub inputs_digest_hex: String,
}

impl DurableRunBinding {
    /// Canonical binding material hashed into the genesis request and the
    /// binding fact record. Round30 encoding: length-framed fields, so no
    /// separator ambiguity (`x|b=y` style collisions are structurally
    /// impossible). This replaces the Round29 pipe-joined encoding; a store
    /// written by the old encoding stays REFERENCE_ONLY evidence.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        framed_material(
            "r30binding",
            &[
                self.run_id.clone(),
                self.workflow.clone(),
                self.plan_digest_hex.clone(),
                self.ir_digest_hex.clone(),
                self.lock_graph_digest_hex.clone(),
                self.reducer_revision.clone(),
                self.semantics_version.clone(),
                self.max_task_attempts.to_string(),
                self.component_contract_pins.join(";"),
                self.resolution_snapshot.clone(),
                self.invocation_policy_digest.clone(),
                self.inputs_digest_hex.clone(),
            ],
        )
    }

    /// The canonical input-snapshot digest over length-framed `key`/`value`
    /// pairs in sorted key order (internal, non-wire). Framing removes the
    /// Round29 ambiguity where `{"a": "x|b=y"}` and `{"a": "x", "b": "y"}`
    /// produced the same digest.
    #[must_use]
    pub fn inputs_digest(inputs: &std::collections::BTreeMap<String, String>) -> String {
        let mut material = String::new();
        for (key, value) in inputs {
            material.push_str(&frame_part(key));
            material.push_str(&frame_part(value));
        }
        fact_digest(&material)
    }

    /// The deterministic genesis request for this binding. The request is
    /// pid-free so a reopened process derives the identical identity.
    #[must_use]
    pub fn genesis_request(&self) -> GenesisRequest {
        GenesisRequest {
            store_namespace: format!("r29-namespace-{}", self.run_id),
            store_identity: store_identity_for(&self.run_id),
            owner_identity: DURABLE_OWNER_IDENTITY.to_string(),
            test_run_id: format!("r29-{}", self.run_id),
            initial_epoch: DURABLE_INITIAL_EPOCH,
            // The genesis request label must be free of path separators, so
            // it carries the deterministic binding digest; the full binding
            // material lives in the binding fact record.
            canonical_material: fact_digest(&self.canonical_material()),
        }
    }
}

/// Reference to one committed journal envelope, mirrored per turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableJournalEventRef {
    /// Per-run canonical order.
    pub journal_seq: u64,
    /// Frozen family name.
    pub event_type: String,
    /// Logical dedupe identity.
    pub event_key: String,
    /// Internal payload digest hex.
    pub payload_digest_hex: String,
}

/// One committed turn mirrored into the durable store.
///
/// Canonical material layout (pipe-separated, deterministic):
/// `turn|turn_no|commit_digest|external_seq|events|processed|commands|projection`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableTurnFact {
    /// Turn ordinal (per-run, from 1).
    pub turn_no: u64,
    /// Turn commit digest hex (the in-memory `TurnCommitDigest`).
    pub commit_digest_hex: String,
    /// The accepted external fact this turn interpreted, if any.
    pub external_seq: Option<u64>,
    /// Every journal envelope covered by this turn, in seq order.
    pub journal_events: Vec<DurableJournalEventRef>,
    /// Processed journal seq after the turn.
    pub processed_seq: u64,
    /// Outbox command ids created by this turn.
    pub command_ids: Vec<String>,
    /// Committed state projection digest hex.
    pub projection_digest_hex: String,
}

impl DurableTurnFact {
    /// Canonical JSON material of the fact (deterministic member order).
    #[must_use]
    pub fn canonical_material(&self) -> String {
        let events = self
            .journal_events
            .iter()
            .map(|event| {
                format!(
                    "{}/{}/{}/{}",
                    event.journal_seq, event.event_type, event.event_key, event.payload_digest_hex,
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "turn|{}|{}|{}|{}|{}|{}|{}",
            self.turn_no,
            self.commit_digest_hex,
            self.external_seq
                .map_or_else(|| "none".to_owned(), |seq| seq.to_string()),
            events,
            self.processed_seq,
            self.command_ids.join(","),
            self.projection_digest_hex,
        )
    }

    /// Deterministic durable transaction / fact identity.
    #[must_use]
    pub fn identity(&self, run_id: &str) -> String {
        format!("r29/{run_id}/turn/{}", self.turn_no)
    }
}

/// Checkpoint binding mirrored after a checkpoint is created (a derived
/// cache pointer, never a second truth).
///
/// Canonical material: `checkpoint|cursor|anchor|ir|semantics|attempts|projection`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableCheckpointBinding {
    /// Journal cursor the checkpoint anchors (processed seq).
    pub journal_cursor: u64,
    /// Journal anchor digest hex.
    pub journal_anchor_hex: String,
    /// Bound plan pin IR digest hex.
    pub plan_ir_digest_hex: String,
    /// Bound semantics version.
    pub semantics_version: String,
    /// Bound attempt budget.
    pub max_task_attempts: u32,
    /// State projection digest hex of the checkpointed state.
    pub state_projection_digest_hex: String,
}

impl DurableCheckpointBinding {
    /// Canonical material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        format!(
            "checkpoint|{}|{}|{}|{}|{}|{}",
            self.journal_cursor,
            self.journal_anchor_hex,
            self.plan_ir_digest_hex,
            self.semantics_version,
            self.max_task_attempts,
            self.state_projection_digest_hex,
        )
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(&self, run_id: &str) -> String {
        format!("r29/{run_id}/checkpoint/{}", self.journal_cursor)
    }
}

/// One authorization-consumption entry (experimental store-bound ledger).
///
/// Canonical material:
/// `resource|kind|ledger_id|reference|units|scope`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableResourceEntry {
    /// Entry kind: grant / batch / reservation / send / settlement / unknown.
    pub kind: String,
    /// Ledger (authorization source) id, e.g. a grant id.
    pub ledger_id: String,
    /// Bound ledger entry this entry references (e.g. the reservation a
    /// settlement settles, or the grant a batch extends). Empty when the
    /// entry has no cross-reference.
    pub reference: Option<String>,
    /// Units this entry accounts (0 for pure markers).
    pub units: u64,
    /// Bound run/request scope the entry belongs to.
    pub scope: String,
}

impl DurableResourceEntry {
    /// Canonical material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        format!(
            "resource|{}|{}|{}|{}|{}",
            self.kind,
            self.ledger_id,
            self.reference.clone().unwrap_or_else(|| "-".to_owned()),
            self.units,
            self.scope,
        )
    }

    /// Deterministic fact identity (caller supplies the per-kind ordinal).
    #[must_use]
    pub fn identity(&self, run_id: &str, ordinal: u64) -> String {
        format!("r29/{run_id}/resource/{}/{}", self.kind, ordinal)
    }

    /// The record-stream fact kind token for this entry.
    #[must_use]
    pub fn fact_kind(&self) -> String {
        format!("{FACT_KIND_RESOURCE_PREFIX}{}", self.kind)
    }

    fn parsed(material: &str) -> Option<(String, String, Option<String>, u64, String)> {
        let parts = material.split('|').collect::<Vec<_>>();
        if parts.len() != 6 || parts[0] != "resource" {
            return None;
        }
        let units = parts[4].parse().ok()?;
        let reference = match parts[3] {
            "-" => None,
            other => Some(other.to_owned()),
        };
        Some((
            parts[1].to_owned(),
            parts[2].to_owned(),
            reference,
            units,
            parts[5].to_owned(),
        ))
    }
}

/// One effect invocation / delivery fact bound to the execution identity.
///
/// Canonical material:
/// `effect|phase|invocation|attempt|occurrence|request_digest|implementation|outcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableEffectEntry {
    /// Phase recorded: `dispatch` or `receipt`.
    pub phase: String,
    /// Invocation identity (stable per occurrence+attempt request).
    pub invocation_id: String,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Occurrence key of the INVOKE.
    pub occurrence: String,
    /// Request digest of the effect request.
    pub request_digest_hex: String,
    /// Implementation identity (adapter/handler the request was bound to).
    pub implementation: String,
    /// Observed outcome token; `UNKNOWN` stays `UNKNOWN` and is never
    /// rewritten by this module.
    pub outcome: String,
}

impl DurableEffectEntry {
    /// Canonical material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        format!(
            "effect|{}|{}|{}|{}|{}|{}|{}",
            self.phase,
            self.invocation_id,
            self.attempt,
            self.occurrence,
            self.request_digest_hex,
            self.implementation,
            self.outcome,
        )
    }

    /// Deterministic fact identity: the same invocation + attempt + phase
    /// maps to the same durable identity, so a repeated send resolves to the
    /// durable idempotent replay, never a second fact.
    #[must_use]
    pub fn identity(&self, run_id: &str) -> String {
        format!(
            "r29/{run_id}/effect/{}/{}/{}",
            self.invocation_id, self.attempt, self.phase,
        )
    }

    /// The record-stream fact kind token for this entry.
    #[must_use]
    pub fn fact_kind(&self) -> String {
        format!("{FACT_KIND_EFFECT_PREFIX}{}", self.phase)
    }
}

// -- Round30 fact records ---------------------------------------------------

/// The store-format fact: first fact of every authoritative Round30 store.
/// Its presence turns strict reopen verification on; its absence marks the
/// store REFERENCE_ONLY (Round29 historical evidence, never a recovery
/// input).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableStoreFormatFact {
    /// Encoding version of the Round30 fact record family.
    pub format_version: u64,
    /// Store identity the fact binds (parsed back and cross-checked on open).
    pub store_identity: String,
}

impl DurableStoreFormatFact {
    /// The fact for one run store.
    #[must_use]
    pub fn for_run(run_id: &str) -> Self {
        Self {
            format_version: DURABLE_FORMAT_VERSION,
            store_identity: store_identity_for(run_id),
        }
    }

    /// Canonical (framed) material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        framed_material(
            "r30format",
            &[self.format_version.to_string(), self.store_identity.clone()],
        )
    }

    /// Deterministic fact identity (one per store).
    #[must_use]
    pub fn identity(run_id: &str) -> String {
        format!("r30/{run_id}/format")
    }
}

/// One mirrored journal envelope with its **full material**: every identity
/// field plus the internal payload encoding, so the recorded payload digest
/// can be recomputed byte-exactly on reopen (never just compared).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableJournalEnvelopeMaterial {
    /// Per-run canonical order.
    pub journal_seq: u64,
    /// Frozen family name.
    pub event_type: String,
    /// Logical dedupe identity.
    pub event_key: String,
    /// Acceptance-assigned event identity.
    pub event_id: String,
    /// Event source.
    pub source: String,
    /// Event target.
    pub target: String,
    /// Internal payload digest hex (`internal_payload_encoding`).
    pub payload_digest_hex: String,
    /// The full internal payload material (the exact encoding the digest
    /// was computed over). Experimental internal encoding, not wire.
    pub payload_material: String,
    /// Dedupe digest hex.
    pub dedupe_digest_hex: String,
}

/// One outbox command bound into a turn fact: identity, slot, payload digest
/// and the committed outbox state token at the turn boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableCommandMaterial {
    /// Derived command id hex.
    pub command_id_hex: String,
    /// Command slot key.
    pub slot: String,
    /// Frozen command name (11-command closure).
    pub command_type: String,
    /// Payload digest hex.
    pub payload_digest_hex: String,
    /// Committed outbox state token (`PENDING`, `DISPATCHING`, ...).
    pub state: String,
}

/// The authoritative Round30 committed-turn fact. It carries the complete
/// interpretable content of one committed turn — envelopes with payload
/// material, decision identities, command identities, the external/processed
/// cursor relations and the projection digest — in one atomically published
/// durable record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableFullTurnFact {
    /// Turn ordinal (per-run, from 1).
    pub turn_no: u64,
    /// Execution epoch of the run.
    pub epoch: u64,
    /// Turn commit digest hex (the in-memory `TurnCommitDigest`).
    pub commit_digest_hex: String,
    /// The accepted external fact this turn interpreted, if any.
    pub external_seq: Option<u64>,
    /// Processed journal seq after the turn.
    pub processed_seq: u64,
    /// Committed state projection digest hex.
    pub projection_digest_hex: String,
    /// Every journal envelope covered by this turn (external fact first,
    /// then this turn's decisions), in seq order, with full payload material.
    pub envelopes: Vec<DurableJournalEnvelopeMaterial>,
    /// `(journal_seq, event_key)` of this turn's internal decisions.
    pub decisions: Vec<(u64, String)>,
    /// Outbox commands created by this turn.
    pub commands: Vec<DurableCommandMaterial>,
}

impl DurableFullTurnFact {
    /// Canonical (framed) material of the full fact. All multi-value and
    /// free-text fields are length-framed; no separator ambiguity exists.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        let mut fields = vec![
            self.turn_no.to_string(),
            self.epoch.to_string(),
            self.commit_digest_hex.clone(),
            self.external_seq
                .map_or_else(|| "none".to_owned(), |seq| seq.to_string()),
            self.processed_seq.to_string(),
            self.projection_digest_hex.clone(),
            self.envelopes.len().to_string(),
        ];
        for envelope in &self.envelopes {
            fields.push(envelope.journal_seq.to_string());
            fields.push(envelope.event_type.clone());
            fields.push(envelope.event_key.clone());
            fields.push(envelope.event_id.clone());
            fields.push(envelope.source.clone());
            fields.push(envelope.target.clone());
            fields.push(envelope.payload_digest_hex.clone());
            fields.push(envelope.payload_material.clone());
            fields.push(envelope.dedupe_digest_hex.clone());
        }
        fields.push(self.decisions.len().to_string());
        for (seq, key) in &self.decisions {
            fields.push(seq.to_string());
            fields.push(key.clone());
        }
        fields.push(self.commands.len().to_string());
        for command in &self.commands {
            fields.push(command.command_id_hex.clone());
            fields.push(command.slot.clone());
            fields.push(command.command_type.clone());
            fields.push(command.payload_digest_hex.clone());
            fields.push(command.state.clone());
        }
        framed_material("r30turn", &fields)
    }

    /// Deterministic durable transaction / fact identity.
    #[must_use]
    pub fn identity(&self, run_id: &str) -> String {
        format!("r30/{run_id}/turn/{}", self.turn_no)
    }

    /// Builds the full fact for one committed turn from the authoritative
    /// in-memory store (journal, outbox and committed-turn record).
    #[must_use]
    pub fn from_committed(
        committed: &af_durability::turn::CommittedTurn,
        store: &af_durability::DurabilityStore,
    ) -> Self {
        let envelopes = committed
            .decision_events
            .iter()
            .map(|(seq, _)| *seq)
            .chain(committed.external_seq)
            .collect::<std::collections::BTreeSet<u64>>()
            .into_iter()
            .filter_map(|seq| {
                store
                    .journal()
                    .iter()
                    .find(|event| event.journal_seq == seq)
            })
            .map(|event| DurableJournalEnvelopeMaterial {
                journal_seq: event.journal_seq,
                event_type: event.event_type.to_owned(),
                event_key: event.event_key.clone(),
                event_id: event.event_id.clone(),
                source: event.source.clone(),
                target: event.target.clone(),
                payload_digest_hex: hex_bytes(&event.payload_digest),
                payload_material: String::from_utf8(
                    af_durability::journal::internal_payload_encoding(&event.payload),
                )
                .unwrap_or_default(),
                dedupe_digest_hex: hex_bytes(&event.dedupe_digest),
            })
            .collect::<Vec<_>>();
        let commands = committed
            .command_ids
            .iter()
            .filter_map(|command_id| store.outbox().entries.get(command_id))
            .map(|entry| DurableCommandMaterial {
                command_id_hex: entry.command_id.hex(),
                slot: entry.slot.0.clone(),
                command_type: entry.command_type.to_owned(),
                payload_digest_hex: hex_bytes(&entry.payload_digest),
                state: outbox_state_token(entry.state),
            })
            .collect::<Vec<_>>();
        Self {
            turn_no: committed.turn.turn_no,
            epoch: committed.turn.epoch,
            commit_digest_hex: committed.digest.hex(),
            external_seq: committed.external_seq,
            processed_seq: committed.processed_seq,
            projection_digest_hex: hex_bytes(&committed.state_projection_digest),
            envelopes,
            decisions: committed.decision_events.clone(),
            commands,
        }
    }
}

/// Stable outbox-state token for fact material (internal observation).
#[must_use]
pub fn outbox_state_token(state: af_durability::outbox::OutboxEntryState) -> String {
    use af_durability::outbox::OutboxEntryState;
    match state {
        OutboxEntryState::Pending => "PENDING".to_owned(),
        OutboxEntryState::Dispatching => "DISPATCHING".to_owned(),
        OutboxEntryState::Delivered { ack } => format!(
            "DELIVERED/{}",
            match ack {
                af_durability::outbox::AckKind::Accepted => "ACCEPTED",
                af_durability::outbox::AckKind::Duplicate => "DUPLICATE",
                af_durability::outbox::AckKind::AlreadySatisfied => "ALREADY_SATISFIED",
            }
        ),
        OutboxEntryState::RetryableTransport => "RETRYABLE_TRANSPORT".to_owned(),
        OutboxEntryState::TransportTerminal => "TRANSPORT_TERMINAL".to_owned(),
    }
}

/// The Round30 checkpoint binding. It binds run identity, epoch, the resolved
/// checkpoint turn, journal cursor, journal anchor, plan/reducer pins and the
/// state projection digest — the checkpoint stays a derived cache, never a
/// second fact source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableCheckpointBindingV2 {
    /// Bound run identity.
    pub run_id: String,
    /// Bound execution epoch.
    pub epoch: u64,
    /// Committed turn the checkpoint anchors (resolved cursor turn).
    pub turn_no: u64,
    /// Journal cursor the checkpoint anchors (processed seq).
    pub journal_cursor: u64,
    /// Journal anchor digest hex.
    pub journal_anchor_hex: String,
    /// Bound plan pin IR digest hex.
    pub plan_ir_digest_hex: String,
    /// Bound reducer revision.
    pub reducer_revision: String,
    /// Bound semantics version.
    pub semantics_version: String,
    /// Bound attempt budget.
    pub max_task_attempts: u32,
    /// State projection digest hex of the checkpointed state.
    pub state_projection_digest_hex: String,
}

impl DurableCheckpointBindingV2 {
    /// Canonical (framed) material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        framed_material(
            "r30checkpoint",
            &[
                self.run_id.clone(),
                self.epoch.to_string(),
                self.turn_no.to_string(),
                self.journal_cursor.to_string(),
                self.journal_anchor_hex.clone(),
                self.plan_ir_digest_hex.clone(),
                self.reducer_revision.clone(),
                self.semantics_version.clone(),
                self.max_task_attempts.to_string(),
                self.state_projection_digest_hex.clone(),
            ],
        )
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(&self) -> String {
        format!("r30/{}/checkpoint/{}", self.run_id, self.journal_cursor)
    }
}

/// One runtime effect fact recorded **only** from real dispatch/completion
/// evidence of the run driver. This is the actual-execution-authority record;
/// the experimental manual RPC path writes the separate `r29.effect_*` fact
/// kinds and can never produce one of these.
///
/// Identity binds Run (identity string), Occurrence, Attempt, Request Digest,
/// the adapter seal (adapter id + implementation digest + profile/policy
/// digests) and the causative outbox command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableEffectRuntimeFact {
    /// `dispatch` or `receipt`.
    pub phase: &'static str,
    /// Composite invocation id (occurrence + node + attempt).
    pub invocation_id: String,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Composition node id.
    pub node_id: String,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Resolved request digest hex.
    pub request_digest_hex: String,
    /// Selected adapter id (the seal).
    pub adapter_id: String,
    /// Exact implementation digest (the seal).
    pub implementation_digest: String,
    /// Owning profile digest, when sealed.
    pub profile_digest: Option<String>,
    /// Node policy digest, when sealed.
    pub policy_digest: Option<String>,
    /// Causative outbox command id hex (`ScheduleTaskAttempt`), when bound.
    pub outbox_command_hex: Option<String>,
    /// Committed turn of the dispatch (dispatch phase only).
    pub dispatched_turn: Option<u64>,
    /// Observed outcome: `PENDING` for dispatch; the latched terminal token
    /// for receipts. `UNKNOWN` stays `UNKNOWN` and is never rewritten.
    pub outcome: String,
    /// Delivery evidence source (`transport`, `manual_recovery`,
    /// `deterministic_test`, `deterministic_simulator`).
    pub delivery_source: String,
}

impl DurableEffectRuntimeFact {
    /// Canonical (framed) material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        framed_material(
            "r30effect",
            &[
                self.phase.to_owned(),
                self.invocation_id.clone(),
                self.occurrence.clone(),
                self.node_id.clone(),
                self.attempt.to_string(),
                self.request_digest_hex.clone(),
                self.adapter_id.clone(),
                self.implementation_digest.clone(),
                self.profile_digest.clone().unwrap_or_default(),
                self.policy_digest.clone().unwrap_or_default(),
                self.outbox_command_hex.clone().unwrap_or_default(),
                self.dispatched_turn
                    .map_or_else(String::new, |turn| turn.to_string()),
                self.outcome.clone(),
                self.delivery_source.clone(),
            ],
        )
    }

    /// Deterministic fact identity: the same (invocation, attempt, phase)
    /// always maps to the same durable identity, so a repeated record is a
    /// durable idempotent replay and divergent material is a conflict.
    #[must_use]
    pub fn identity(&self, run_id: &str) -> String {
        format!(
            "r30/{run_id}/effect/{}/{}/a{}",
            self.phase, self.invocation_id, self.attempt
        )
    }

    /// The record-stream fact kind token.
    #[must_use]
    pub fn fact_kind(&self) -> &'static str {
        if self.phase == "dispatch" {
            FACT_KIND_EFFECT_RUNTIME_DISPATCH
        } else {
            FACT_KIND_EFFECT_RUNTIME_RECEIPT
        }
    }
}

/// Why the durable mirror refused or stays blocked, for status views.
/// Round31 authoritative reversible store-format fact (`r31.store_format`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableStoreFormatR31 {
    /// Format version (`DURABLE_FORMAT_R31_VERSION == 2`).
    pub version: u64,
    /// Bound store identity.
    pub store_identity: String,
    /// Experimental reversible codec version (`r31.codec.v1`).
    pub codec_version: String,
    /// Explicit owner authorization grant id (`AF-R31-DURABLE-GRANT-001`).
    pub grant_id: String,
}

impl DurableStoreFormatR31 {
    /// Builds the Round31 format fact for one run.
    #[must_use]
    pub fn for_run(run_id: &str) -> Self {
        Self {
            version: DURABLE_FORMAT_R31_VERSION,
            store_identity: store_identity_for(run_id),
            codec_version: crate::durable_codec::R31_CODEC_VERSION.to_owned(),
            grant_id: DURABLE_GRANT_R31_ID.to_owned(),
        }
    }

    /// Canonical injective length-prefixed material.
    #[must_use]
    pub fn canonical_material(&self) -> String {
        let mut w = crate::durable_codec::FrameWriter::new();
        w.write_str("r31format");
        w.write_u64(self.version);
        w.write_str(&self.store_identity);
        w.write_str(&self.codec_version);
        w.write_str(&self.grant_id);
        w.finish().unwrap_or_default()
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(run_id: &str) -> String {
        format!("r31/{run_id}/format")
    }
}

/// Parses an `r31.store_format` fact strictly.
#[must_use]
pub fn parse_r31_store_format(material: &str) -> Option<DurableStoreFormatR31> {
    let mut r = crate::durable_codec::FrameReader::new(material).ok()?;
    if r.read_str().ok()? != "r31format" {
        return None;
    }
    let version = r.read_u64().ok()?;
    let store_identity = r.read_string().ok()?;
    let codec_version = r.read_string().ok()?;
    let grant_id = r.read_string().ok()?;
    r.finish().ok()?;
    Some(DurableStoreFormatR31 {
        version,
        store_identity,
        codec_version,
        grant_id,
    })
}

/// Explicit Session / Project / Run historical read-access authority binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalAccessBinding {
    /// Owning session identity.
    pub session_id: String,
    /// Owning project identity (or workspace/workflow scope).
    pub project_id: String,
    /// Access scope token (e.g. `"session_owner_readonly"`).
    pub scope: String,
}

/// Explicit host-issued grant authorizing a fresh process or authorized caller
/// to read a specific run's persisted history read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalAccessGrant {
    /// Governance grant id (`AF-R31-DURABLE-GRANT-001`).
    pub grant_id: String,
    /// Bound run id.
    pub run_id: String,
    /// Bound owning session id.
    pub session_id: String,
    /// Bound owning project id.
    pub project_id: String,
    /// Bound store identity.
    pub store_identity: String,
    /// Scope token (`"read_only_history_replay"`).
    pub scope: String,
    /// Deterministic correlation token (not sufficient authorization alone).
    pub token: String,
    /// Host-secret-bound capability required in addition to the correlation token.
    pub host_capability: String,
}

/// Derives the host-bound historical access token for a `(run_id, access)` pair.
#[must_use]
pub fn derive_historical_access_token(
    run_id: &str,
    access: &HistoricalAccessBinding,
    binding_digest_hex: &str,
) -> String {
    let mut w = crate::durable_codec::FrameWriter::new();
    w.write_str("r31.historical-access-token.v1");
    w.write_str(DURABLE_GRANT_R31_ID);
    w.write_str(&store_identity_for(run_id));
    w.write_str(run_id);
    w.write_str(&access.session_id);
    w.write_str(&access.project_id);
    w.write_str(&access.scope);
    w.write_str(binding_digest_hex);
    let material = w.finish().unwrap_or_default();
    frame_hash("r31.historical-access", material.as_bytes())
        .as_hex()
        .to_string()
}

/// Issues a read-only historical access grant for a run given its recorded
/// access binding and binding digest.
#[must_use]
pub fn issue_historical_access_grant(
    run_id: &str,
    access: &HistoricalAccessBinding,
    binding_digest_hex: &str,
) -> HistoricalAccessGrant {
    HistoricalAccessGrant {
        grant_id: DURABLE_GRANT_R31_ID.to_owned(),
        run_id: run_id.to_owned(),
        session_id: access.session_id.clone(),
        project_id: access.project_id.clone(),
        store_identity: store_identity_for(run_id),
        scope: "read_only_history_replay".to_owned(),
        token: derive_historical_access_token(run_id, access, binding_digest_hex),
        host_capability: String::new(),
    }
}

/// Issues a read-only grant with the root host's non-public capability. The
/// deterministic token remains only a correlation digest.
#[must_use]
pub fn issue_historical_access_grant_with_host(
    authority: &crate::durable_takeover::R32HostAuthority,
    run_id: &str,
    access: &HistoricalAccessBinding,
    binding_digest_hex: &str,
) -> HistoricalAccessGrant {
    let mut grant = issue_historical_access_grant(run_id, access, binding_digest_hex);
    grant.host_capability =
        authority.seal_historical_capability(run_id, access, binding_digest_hex, &grant.token);
    grant
}

/// Verifies whether a caller `(requester_session, requester_project, grant)` is
/// authorized to open a run's full persisted history.
pub fn verify_historical_access(
    authority: &crate::durable_takeover::R32HostAuthority,
    run_id: &str,
    recorded_access: &HistoricalAccessBinding,
    binding_digest_hex: &str,
    requester_session: Option<&str>,
    requester_project: Option<&str>,
    grant: Option<&HistoricalAccessGrant>,
) -> Result<(), DurableRunError> {
    // CLI/Session labels are routing metadata, never host identity proof.
    let _ = (requester_session, requester_project);
    if let Some(grant) = grant {
        let expected_store = store_identity_for(run_id);
        let expected_token =
            derive_historical_access_token(run_id, recorded_access, binding_digest_hex);
        let expected_capability = authority.seal_historical_capability(
            run_id,
            recorded_access,
            binding_digest_hex,
            &expected_token,
        );
        if grant.grant_id == DURABLE_GRANT_R31_ID
            && grant.run_id == run_id
            && grant.session_id == recorded_access.session_id
            && grant.project_id == recorded_access.project_id
            && grant.store_identity == expected_store
            && grant.scope == "read_only_history_replay"
            && grant.token == expected_token
            && grant.host_capability == expected_capability
        {
            return Ok(());
        }
        return Err(DurableRunError::AccessDenied(format!(
            "historical access grant rejected for run {run_id:?}"
        )));
    }
    Err(DurableRunError::AccessDenied(format!(
        "caller lacks a host-authorized read-only historical grant for run {run_id:?}; self-reported Session/Project is insufficient"
    )))
}

/// Complete historical materials persisted at run genesis (`r31.run_history`):
/// full binding digests, complete workflow document JSON (source of IR,
/// PlanCore, LockGraph and Admission), complete run input snapshot, and
/// explicit session/project historical access binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableRunHistoryR31 {
    /// Sealed admission binding digests.
    pub binding: DurableRunBinding,
    /// Full workflow document JSON as admitted (not a summary).
    pub document_json: String,
    /// Complete admitted run input snapshot.
    pub inputs: BTreeMap<String, String>,
    /// Historical read-access binding (session/project/scope).
    pub access: HistoricalAccessBinding,
}

impl DurableRunHistoryR31 {
    /// Encodes the complete historical materials using injective framing.
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut w = crate::durable_codec::FrameWriter::new();
        w.write_str("r31history");
        w.write_str(&self.binding.run_id);
        w.write_str(&self.binding.workflow);
        w.write_str(&self.binding.plan_digest_hex);
        w.write_str(&self.binding.ir_digest_hex);
        w.write_str(&self.binding.lock_graph_digest_hex);
        w.write_str(&self.binding.reducer_revision);
        w.write_str(&self.binding.semantics_version);
        w.write_u32(self.binding.max_task_attempts);
        w.write_len(self.binding.component_contract_pins.len())
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        for pin in &self.binding.component_contract_pins {
            w.write_str(pin);
        }
        w.write_str(&self.binding.resolution_snapshot);
        w.write_str(&self.binding.invocation_policy_digest);
        w.write_str(&self.binding.inputs_digest_hex);
        w.write_str(&self.document_json);
        w.write_len(self.inputs.len())
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        for (k, v) in &self.inputs {
            w.write_str(k);
            w.write_str(v);
        }
        w.write_str(&self.access.session_id);
        w.write_str(&self.access.project_id);
        w.write_str(&self.access.scope);
        w.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(&self) -> String {
        format!("r31/{}/history", self.binding.run_id)
    }
}

/// Strictly parses an `r31.run_history` fact and verifies its `inputs_digest_hex`.
pub fn parse_r31_history(material: &str) -> Result<DurableRunHistoryR31, DurableRunError> {
    let mut r = crate::durable_codec::FrameReader::new(material)
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let tag = r
        .read_str()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if tag != "r31history" {
        return Err(DurableRunError::CodecRejected(format!(
            "expected r31history tag, got {tag:?}"
        )));
    }
    let run_id = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let workflow = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let plan_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let ir_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let lock_graph_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let reducer_revision = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let semantics_version = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let max_task_attempts = r
        .read_u32()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let pin_len = r
        .read_len()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let mut component_contract_pins = Vec::with_capacity(pin_len);
    for _ in 0..pin_len {
        component_contract_pins.push(
            r.read_string()
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        );
    }
    let resolution_snapshot = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let invocation_policy_digest = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let inputs_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let document_json = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let input_len = r
        .read_len()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let mut inputs = BTreeMap::new();
    for _ in 0..input_len {
        let k = r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        let v = r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        if inputs.insert(k.clone(), v).is_some() {
            return Err(DurableRunError::CodecRejected(format!(
                "duplicate input key {k:?} in r31.run_history"
            )));
        }
    }
    let session_id = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let project_id = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let scope = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    r.finish()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;

    if DurableRunBinding::inputs_digest(&inputs) != inputs_digest_hex {
        return Err(DurableRunError::FactContinuity(
            "r31.run_history inputs_digest_hex does not match carried inputs".into(),
        ));
    }
    if session_id.is_empty() || project_id.is_empty() || scope.is_empty() {
        return Err(DurableRunError::FactContinuity(
            "r31.run_history carries empty historical access binding".into(),
        ));
    }
    Ok(DurableRunHistoryR31 {
        binding: DurableRunBinding {
            run_id,
            plan_digest_hex,
            ir_digest_hex,
            lock_graph_digest_hex,
            reducer_revision,
            semantics_version,
            workflow,
            max_task_attempts,
            component_contract_pins,
            resolution_snapshot,
            invocation_policy_digest,
            inputs_digest_hex,
        },
        document_json,
        inputs,
        access: HistoricalAccessBinding {
            session_id,
            project_id,
            scope,
        },
    })
}

/// Complete, reversible Round31 committed-turn fact (`r31.turn`):
/// atomically commits Journal envelopes (with full reversible payloads),
/// Decisions, full Command payloads + Outbox state, store `state_version`,
/// commit/projection digests, and optional full reversible Checkpoint snapshot
/// in ONE single P36 durable transaction.
#[derive(Debug, Clone)]
pub struct DurableTurnFactR31 {
    /// Bound run id.
    pub run_id: String,
    /// Turn ordinal (1..=N).
    pub turn_no: u64,
    /// Execution epoch.
    pub epoch: u64,
    /// Authoritative `DurabilityStore` state version after this turn.
    pub state_version: u64,
    /// `TurnCommitDigest` hex.
    pub commit_digest_hex: String,
    /// Interpreted external fact seq, if any (`None` for scheduling turns).
    pub external_seq: Option<u64>,
    /// Processed journal seq after this turn.
    pub processed_seq: u64,
    /// Committed `SemanticStateProjection` digest hex.
    pub projection_digest_hex: String,
    /// Full reversible journal envelopes covered by this turn.
    pub envelopes: Vec<af_durability::JournalEventEnvelope>,
    /// `(journal_seq, event_key)` of this turn's internal decisions.
    pub decisions: Vec<(u64, String)>,
    /// Full reversible outbox commands created by this turn.
    pub commands: Vec<af_durability::OutboxEntry>,
    /// Optional full reversible checkpoint snapshot encoded via
    /// `durable_codec::encode_checkpoint_snapshot`.
    pub checkpoint_encoded: Option<String>,
}

impl DurableTurnFactR31 {
    /// Builds a complete reversible turn fact from a staged candidate store
    /// *before* memory publication.
    pub fn from_staged(
        committed: &af_durability::turn::CommittedTurn,
        candidate_store: &af_durability::DurabilityStore,
        checkpoint: Option<&af_durability::CheckpointStateSnapshot>,
    ) -> Result<Self, DurableRunError> {
        let envelopes = committed
            .decision_events
            .iter()
            .map(|(seq, _)| *seq)
            .chain(committed.external_seq)
            .collect::<std::collections::BTreeSet<u64>>()
            .into_iter()
            .map(|seq| {
                candidate_store
                    .journal()
                    .iter()
                    .find(|event| event.journal_seq == seq)
                    .cloned()
                    .ok_or_else(|| {
                        DurableRunError::FactContinuity(format!(
                            "staged turn {} references missing journal seq {seq}",
                            committed.turn.turn_no
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let commands = committed
            .command_ids
            .iter()
            .map(|command_id| {
                candidate_store
                    .outbox()
                    .entries
                    .get(command_id)
                    .cloned()
                    .ok_or_else(|| {
                        DurableRunError::FactContinuity(format!(
                            "staged turn {} references missing outbox command {}",
                            committed.turn.turn_no,
                            command_id.hex()
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let checkpoint_encoded = match checkpoint {
            Some(snap) => Some(
                crate::durable_codec::encode_checkpoint_snapshot(
                    committed.turn.turn_no,
                    candidate_store.reducer_revision(),
                    snap,
                )
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
            ),
            None => None,
        };
        Ok(Self {
            run_id: committed.turn.run_id.clone(),
            turn_no: committed.turn.turn_no,
            epoch: committed.turn.epoch,
            state_version: candidate_store.version(),
            commit_digest_hex: committed.digest.hex(),
            external_seq: committed.external_seq,
            processed_seq: committed.processed_seq,
            projection_digest_hex: hex_bytes(&committed.state_projection_digest),
            envelopes,
            decisions: committed.decision_events.clone(),
            commands,
            checkpoint_encoded,
        })
    }

    /// Encodes this turn fact reversibly with injective length-prefixed framing.
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut w = crate::durable_codec::FrameWriter::new();
        w.write_str("r31turn");
        w.write_str(crate::durable_codec::R31_CODEC_VERSION);
        w.write_str(&self.run_id);
        w.write_u64(self.turn_no);
        w.write_u64(self.epoch);
        w.write_u64(self.state_version);
        w.write_str(&self.commit_digest_hex);
        match self.external_seq {
            None => w.write_bool(false),
            Some(seq) => {
                w.write_bool(true);
                w.write_u64(seq);
            }
        }
        w.write_u64(self.processed_seq);
        w.write_str(&self.projection_digest_hex);
        w.write_len(self.envelopes.len())
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        for env in &self.envelopes {
            crate::durable_codec::write_journal_envelope(&mut w, env)
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        }
        w.write_len(self.decisions.len())
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        for (seq, key) in &self.decisions {
            w.write_u64(*seq);
            w.write_str(key);
        }
        w.write_len(self.commands.len())
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        for cmd in &self.commands {
            crate::durable_codec::write_outbox_entry(&mut w, cmd)
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        }
        match &self.checkpoint_encoded {
            None => w.write_bool(false),
            Some(encoded) => {
                w.write_bool(true);
                w.write_str(encoded);
            }
        }
        w.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(&self) -> String {
        format!("r31/{}/turn/{}", self.run_id, self.turn_no)
    }
}

/// Strictly decodes an `r31.turn` fact, recomputing every envelope payload
/// digest, command id, and command payload digest.
pub fn parse_r31_turn(material: &str) -> Result<DurableTurnFactR31, DurableRunError> {
    let mut r = crate::durable_codec::FrameReader::new(material)
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let tag = r
        .read_str()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if tag != "r31turn" {
        return Err(DurableRunError::CodecRejected(format!(
            "expected r31turn tag, got {tag:?}"
        )));
    }
    let codec_ver = r
        .read_str()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if codec_ver != crate::durable_codec::R31_CODEC_VERSION {
        return Err(DurableRunError::CodecRejected(format!(
            "unsupported turn codec version {codec_ver:?}"
        )));
    }
    let run_id = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let turn_no = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let epoch = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let state_version = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let commit_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let external_seq = if r
        .read_bool()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?
    {
        Some(
            r.read_u64()
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        )
    } else {
        None
    };
    let processed_seq = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let projection_digest_hex = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;

    let env_len = r
        .read_len()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let mut envelopes = Vec::with_capacity(env_len);
    for _ in 0..env_len {
        let env = crate::durable_codec::read_journal_envelope(&mut r)
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        if env.run_id != run_id || env.execution_epoch != epoch {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {turn_no} envelope seq {} binds foreign run/epoch",
                env.journal_seq
            )));
        }
        envelopes.push(env);
    }

    let dec_len = r
        .read_len()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let mut decisions = Vec::with_capacity(dec_len);
    for _ in 0..dec_len {
        let seq = r
            .read_u64()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        let key = r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
        decisions.push((seq, key));
    }

    let cmd_len = r
        .read_len()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let mut commands = Vec::with_capacity(cmd_len);
    for _ in 0..cmd_len {
        commands.push(
            crate::durable_codec::read_outbox_entry(&mut r, &run_id, epoch)
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        );
    }

    let checkpoint_encoded = if r
        .read_bool()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?
    {
        Some(
            r.read_string()
                .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        )
    } else {
        None
    };
    r.finish()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;

    Ok(DurableTurnFactR31 {
        run_id,
        turn_no,
        epoch,
        state_version,
        commit_digest_hex,
        external_seq,
        processed_seq,
        projection_digest_hex,
        envelopes,
        decisions,
        commands,
        checkpoint_encoded,
    })
}

/// Standalone Round31 reversible checkpoint fact (`r31.checkpoint`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableCheckpointFactR31 {
    /// Bound run id.
    pub run_id: String,
    /// Anchored turn ordinal.
    pub turn_no: u64,
    /// Anchored journal cursor.
    pub journal_cursor: u64,
    /// Full reversible encoded snapshot (`durable_codec::encode_checkpoint_snapshot`).
    pub encoded_snapshot: String,
}

impl DurableCheckpointFactR31 {
    /// Canonical framed material.
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut w = crate::durable_codec::FrameWriter::new();
        w.write_str("r31checkpoint");
        w.write_str(&self.run_id);
        w.write_u64(self.turn_no);
        w.write_u64(self.journal_cursor);
        w.write_str(&self.encoded_snapshot);
        w.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))
    }

    /// Deterministic fact identity keyed by `(run_id, turn_no, cursor)` so
    /// multiple turns sharing the same `journal_cursor` never collide.
    #[must_use]
    pub fn identity(&self) -> String {
        format!(
            "r31/{}/checkpoint/t{}/c{}",
            self.run_id, self.turn_no, self.journal_cursor
        )
    }
}

/// Strictly parses an `r31.checkpoint` fact.
pub fn parse_r31_checkpoint(material: &str) -> Result<DurableCheckpointFactR31, DurableRunError> {
    let mut r = crate::durable_codec::FrameReader::new(material)
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let tag = r
        .read_str()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if tag != "r31checkpoint" {
        return Err(DurableRunError::CodecRejected(format!(
            "expected r31checkpoint tag, got {tag:?}"
        )));
    }
    let run_id = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let turn_no = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let journal_cursor = r
        .read_u64()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let encoded_snapshot = r
        .read_string()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    r.finish()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    Ok(DurableCheckpointFactR31 {
        run_id,
        turn_no,
        journal_cursor,
        encoded_snapshot,
    })
}

/// Round31 runtime effect dispatch / receipt fact (`r31.effect_dispatch` /
/// `r31.effect_receipt`) bound to a durably committed Outbox `command_id_hex`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableEffectRuntimeFactR31 {
    /// `"dispatch"` or `"receipt"`.
    pub phase: String,
    /// Bound run id.
    pub run_id: String,
    /// Bound execution epoch.
    pub epoch: u64,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Invocation id.
    pub invocation_id: String,
    /// Request digest hex.
    pub request_digest_hex: String,
    /// Adapter seal: adapter id.
    pub adapter_id: String,
    /// Adapter seal: implementation digest.
    pub implementation_digest: String,
    /// Adapter seal: profile digest.
    pub profile_digest: String,
    /// Causal committed Outbox `CommandId` hex (must exist in a committed turn).
    pub command_id_hex: String,
    /// Outbox state token at this transition.
    pub outbox_state: String,
    /// Outcome (`PENDING`, `SUCCEEDED`, `FAILED`, `CANCELLED`, `UNKNOWN`).
    pub outcome: String,
    /// Additional bounded detail.
    pub detail: String,
}

impl DurableEffectRuntimeFactR31 {
    /// Canonical injective framed material.
    pub fn canonical_material(&self) -> Result<String, DurableRunError> {
        let mut w = crate::durable_codec::FrameWriter::new();
        w.write_str("r31effect");
        w.write_str(&self.phase);
        w.write_str(&self.run_id);
        w.write_u64(self.epoch);
        w.write_str(&self.occurrence);
        w.write_u32(self.attempt);
        w.write_str(&self.invocation_id);
        w.write_str(&self.request_digest_hex);
        w.write_str(&self.adapter_id);
        w.write_str(&self.implementation_digest);
        w.write_str(&self.profile_digest);
        w.write_str(&self.command_id_hex);
        w.write_str(&self.outbox_state);
        w.write_str(&self.outcome);
        w.write_str(&self.detail);
        w.finish()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))
    }

    /// Deterministic fact identity.
    #[must_use]
    pub fn identity(&self) -> String {
        format!(
            "r31/{}/effect/{}/{}/{}",
            self.run_id, self.phase, self.invocation_id, self.attempt
        )
    }

    /// Fact kind token.
    #[must_use]
    pub fn fact_kind(&self) -> &'static str {
        if self.phase == "dispatch" {
            FACT_KIND_R31_EFFECT_DISPATCH
        } else {
            FACT_KIND_R31_EFFECT_RECEIPT
        }
    }
}

/// Strictly parses an `r31.effect_dispatch` / `r31.effect_receipt` fact.
pub fn parse_r31_effect(material: &str) -> Result<DurableEffectRuntimeFactR31, DurableRunError> {
    let mut r = crate::durable_codec::FrameReader::new(material)
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    let tag = r
        .read_str()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if tag != "r31effect" {
        return Err(DurableRunError::CodecRejected(format!(
            "expected r31effect tag, got {tag:?}"
        )));
    }
    let fact = DurableEffectRuntimeFactR31 {
        phase: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        run_id: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        epoch: r
            .read_u64()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        occurrence: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        attempt: r
            .read_u32()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        invocation_id: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        request_digest_hex: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        adapter_id: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        implementation_digest: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        profile_digest: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        command_id_hex: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        outbox_state: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        outcome: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
        detail: r
            .read_string()
            .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?,
    };
    r.finish()
        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
    if fact.phase != "dispatch" && fact.phase != "receipt" {
        return Err(DurableRunError::FactContinuity(format!(
            "invalid r31 effect phase {:?}",
            fact.phase
        )));
    }
    Ok(fact)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableBlockReason {
    /// Stable machine code.
    pub code: String,
    /// Human-readable detail (no credentials).
    pub detail: String,
}

/// Read-only status of one durable run store. The booleans are independent
/// observations (authority, binding, format class), not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableStoreStatus {
    /// Sandbox canonical root.
    pub root: String,
    /// Store identity.
    pub store_identity: String,
    /// Owner identity.
    pub owner_identity: String,
    /// Whether a sealed store authority is held and verified.
    pub authority_verified: bool,
    /// Authoritative head generation (0 when nothing is committed).
    pub generation: u64,
    /// Authoritative state revision.
    pub state_revision: u64,
    /// Durable fact records recovered from the stream.
    pub fact_count: usize,
    /// Durable transaction index size.
    pub indexed_transactions: usize,
    /// Highest mirrored turn ordinal (0 when none).
    pub mirrored_turns: u64,
    /// Journal cursor (highest mirrored processed seq).
    pub journal_cursor: u64,
    /// Resource entries by kind.
    pub resource_counts: BTreeMap<String, usize>,
    /// Total resource units settled.
    pub settled_units: u64,
    /// Effect entries recorded.
    pub effect_count: usize,
    /// Checkpoint bindings recorded.
    pub checkpoint_bindings: usize,
    /// Binding verification verdict on open.
    pub binding_verified: bool,
    /// Store format token: `AUTHORITATIVE_R31_RECOVERABLE`,
    /// `AUTHORITATIVE_R30`, or `REFERENCE_ONLY` (Round29-era evidence).
    pub format: String,
    /// Whether the store carries an authoritative format fact (R30 or R31).
    pub authoritative: bool,
    /// Whether the store carries complete reversible R31 facts eligible for
    /// cross-process read-only semantic replay.
    pub recoverable_semantic_replay: bool,
    /// Commit boundary classification (`PRE_PUBLICATION_DURABLE_R31`,
    /// `POST_TURN_MIRROR_R30`, or `REFERENCE_ONLY_R29`).
    pub commit_authority: String,
    /// Convenience inverse of `authoritative`.
    pub reference_only: bool,
    /// Restore maturity and scope markers.
    pub scope: String,
    pub cross_process_execution_restore: String,
    pub persistent_resource_ledger: String,
    /// Explicit blocks, always present for honesty.
    pub blocks: Vec<DurableBlockReason>,
}

/// One durable commit receipt mirrored back to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableFactReceipt {
    /// Fact identity.
    pub identity: String,
    /// `ORIGINAL_COMMIT` or `IDEMPOTENT_REPLAY_EXISTING_COMMIT`.
    pub outcome: String,
    /// Generation published (or the original's generation on replay).
    pub generation: u64,
    /// State revision after the commit (unchanged on replay).
    pub state_revision: u64,
}

/// Errors surfaced by the durable store. Every backend refusal keeps the
/// stable backend diagnostic code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurableRunError {
    /// The run id cannot name a sandbox or a lock record.
    RunIdentityRejected(String),
    /// The sandbox exists but does not match the supplied binding.
    BindingMismatch(String),
    /// The sandbox is legacy V0 or in a partial state; never upgraded.
    SandboxStateRefused(String),
    /// Genesis/bootstrap/commit failed; the payload is the backend code.
    Backend(String),
    /// The fact stream does not satisfy continuity/pre-commit rules.
    FactContinuity(String),
    /// A business rule of the experimental ledger refused the entry.
    LedgerRefused(String),
    /// P35 writer guard could not be acquired (returned cleanly, never panicked).
    WriterGuardUnavailable(String),
    /// Same fact identity with divergent material rejected before disk publish.
    FactConflict(String),
    /// Caller lacks session/project ownership or valid historical access grant.
    AccessDenied(String),
    /// Reversible codec rejected malformed/truncated/out-of-bounds material.
    CodecRejected(String),
}

impl DurableRunError {
    /// Stable machine code (`durable_*`).
    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::RunIdentityRejected(_) => "durable_run_identity_rejected".to_owned(),
            Self::BindingMismatch(_) => "durable_binding_mismatch".to_owned(),
            Self::SandboxStateRefused(_) => "durable_sandbox_state_refused".to_owned(),
            Self::Backend(code) => format!("durable_backend_{code}"),
            Self::FactContinuity(_) => "durable_fact_continuity_rejected".to_owned(),
            Self::LedgerRefused(_) => "durable_ledger_refused".to_owned(),
            Self::WriterGuardUnavailable(_) => "durable_writer_guard_unavailable".to_owned(),
            Self::FactConflict(_) => "durable_fact_conflict".to_owned(),
            Self::AccessDenied(_) => "historical_access_denied".to_owned(),
            Self::CodecRejected(_) => "durable_codec_rejected".to_owned(),
        }
    }

    /// Detail text.
    #[must_use]
    pub fn detail(&self) -> &str {
        match self {
            Self::RunIdentityRejected(detail)
            | Self::BindingMismatch(detail)
            | Self::SandboxStateRefused(detail)
            | Self::Backend(detail)
            | Self::FactContinuity(detail)
            | Self::LedgerRefused(detail)
            | Self::WriterGuardUnavailable(detail)
            | Self::FactConflict(detail)
            | Self::AccessDenied(detail)
            | Self::CodecRejected(detail) => detail,
        }
    }

    /// The static composition-error code for this variant (backend codes
    /// collapse into one static family code; the detail carries the exact
    /// backend diagnostic).
    #[must_use]
    pub const fn static_code(&self) -> &'static str {
        match self {
            Self::RunIdentityRejected(_) => "durable_run_identity_rejected",
            Self::BindingMismatch(_) => "durable_binding_mismatch",
            Self::SandboxStateRefused(_) => "durable_sandbox_state_refused",
            Self::Backend(_) => "durable_backend_refused",
            Self::FactContinuity(_) => "durable_fact_continuity_rejected",
            Self::LedgerRefused(_) => "durable_ledger_refused",
            Self::WriterGuardUnavailable(_) => "durable_writer_guard_unavailable",
            Self::FactConflict(_) => "durable_fact_conflict",
            Self::AccessDenied(_) => "historical_access_denied",
            Self::CodecRejected(_) => "durable_codec_rejected",
        }
    }

    /// Converts into a [`CompositionError`] with the durable code.
    #[must_use]
    pub fn into_composition_error(self) -> CompositionError {
        CompositionError::new(self.static_code(), self.detail().to_owned())
    }
}

impl std::fmt::Display for DurableRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

/// One recovered durable fact record (parsed and digest-verified from the
/// protected stream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredFact {
    /// Stream seq (per-store, from 1).
    pub stream_seq: u64,
    /// Fact kind token (narrative category).
    pub fact_kind: String,
    /// Fact identity (idempotency key).
    pub identity: String,
    /// Canonical material carried by the record.
    pub material: String,
    /// Record chain digest hex.
    pub record_digest_hex: String,
}

/// A durable read-only view recovered from disk. It never holds a write
/// handle and never re-executes anything.
#[derive(Debug)]
pub struct DurableRunView {
    binding: DurableRunBinding,
    status: DurableStoreStatus,
    facts: Vec<RecoveredFact>,
}

impl DurableRunView {
    /// The recovered status.
    #[must_use]
    pub fn status(&self) -> &DurableStoreStatus {
        &self.status
    }

    /// The recovered facts, in stream order.
    #[must_use]
    pub fn facts(&self) -> &[RecoveredFact] {
        &self.facts
    }

    /// The binding the view was opened against.
    #[must_use]
    pub fn binding(&self) -> &DurableRunBinding {
        &self.binding
    }

    /// The full Round31 historical materials, when this store uses the R31
    /// reversible recoverable format.
    #[must_use]
    pub fn history_r31(&self) -> Option<DurableRunHistoryR31> {
        self.facts
            .iter()
            .find(|fact| fact.fact_kind == FACT_KIND_R31_HISTORY)
            .and_then(|fact| parse_r31_history(&fact.material).ok())
    }

    /// The recorded historical read-access binding, when present.
    #[must_use]
    pub fn access_binding(&self) -> Option<HistoricalAccessBinding> {
        self.history_r31().map(|history| history.access)
    }

    /// Returns the binding digest used when issuing or verifying a
    /// [`HistoricalAccessGrant`] for this run.
    #[must_use]
    pub fn binding_digest_hex(&self) -> String {
        fact_digest(&self.binding.canonical_material())
    }
}

/// Resource ledger state derived from persisted facts. Recomputed from the
/// fact list on every query, so a reopened store derives exactly the same
/// numbers from disk (reopen never refreshes a grant).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceLedgerState {
    /// Granted units per ledger id (grants + admitted batches).
    pub granted: BTreeMap<String, u64>,
    /// Per reservation identity: `(ledger, total, in_flight)`.
    pub reservations: BTreeMap<String, (String, u64, u64)>,
    /// Sent units per reservation identity.
    pub sent_by_reservation: BTreeMap<String, u64>,
    /// Settled units per reservation identity.
    pub settled_by_reservation: BTreeMap<String, u64>,
    /// Unknown units per reservation identity.
    pub unknown_by_reservation: BTreeMap<String, u64>,
    /// Settled units per ledger id.
    pub settled: BTreeMap<String, u64>,
    /// Unknown (sent, result never committed) units per ledger id.
    pub unknown: BTreeMap<String, u64>,
    /// Sent units per ledger id.
    pub sent: BTreeMap<String, u64>,
}

impl ResourceLedgerState {
    fn from_facts(facts: &[RecoveredFact]) -> Result<Self, DurableRunError> {
        let mut state = Self::default();
        for fact in facts {
            let Some(kind) = fact.fact_kind.strip_prefix(FACT_KIND_RESOURCE_PREFIX) else {
                continue;
            };
            let Some((entry_kind, ledger, reference, units, _scope)) =
                DurableResourceEntry::parsed(&fact.material)
            else {
                return Err(DurableRunError::FactContinuity(format!(
                    "resource fact {} has malformed material",
                    fact.identity
                )));
            };
            if kind != entry_kind {
                return Err(DurableRunError::FactContinuity(format!(
                    "resource fact {} carries kind {kind:?} but material says {entry_kind:?}",
                    fact.identity
                )));
            }
            match entry_kind.as_str() {
                RESOURCE_KIND_GRANT => {
                    Self::add_units(&mut state.granted, &ledger, units, fact, "grant")?;
                }
                RESOURCE_KIND_BATCH => {
                    let Some(grant) = reference else {
                        return Err(DurableRunError::FactContinuity(format!(
                            "batch fact {} does not reference its grant",
                            fact.identity
                        )));
                    };
                    if !state.granted.contains_key(&grant) {
                        return Err(DurableRunError::FactContinuity(format!(
                            "batch fact {} references unknown grant {grant:?}",
                            fact.identity
                        )));
                    }
                    Self::add_units(&mut state.granted, &grant, units, fact, "batch")?;
                }
                RESOURCE_KIND_RESERVATION => {
                    if state.reservations.contains_key(&fact.identity) {
                        return Err(DurableRunError::FactContinuity(format!(
                            "reservation identity {} duplicated",
                            fact.identity
                        )));
                    }
                    state
                        .reservations
                        .insert(fact.identity.clone(), (ledger, units, units));
                }
                RESOURCE_KIND_SEND => {
                    let Some(reservation) = &reference else {
                        return Err(DurableRunError::FactContinuity(format!(
                            "send fact {} does not reference its reservation",
                            fact.identity
                        )));
                    };
                    let Some((reservation_ledger, _, in_flight)) =
                        state.reservations.get_mut(reservation)
                    else {
                        return Err(DurableRunError::FactContinuity(format!(
                            "send fact {} references unknown reservation {reservation:?}",
                            fact.identity
                        )));
                    };
                    if *in_flight < units {
                        return Err(DurableRunError::FactContinuity(format!(
                            "send fact {} overdraws reservation {reservation:?}",
                            fact.identity
                        )));
                    }
                    *in_flight -= units;
                    Self::add_units(
                        &mut state.sent_by_reservation,
                        reservation,
                        units,
                        fact,
                        "send",
                    )?;
                    Self::add_units(&mut state.sent, reservation_ledger, units, fact, "send")?;
                }
                RESOURCE_KIND_SETTLEMENT | RESOURCE_KIND_UNKNOWN => {
                    let Some(reservation) = &reference else {
                        return Err(DurableRunError::FactContinuity(format!(
                            "{entry_kind} fact {} does not reference its reservation",
                            fact.identity
                        )));
                    };
                    let Some((reservation_ledger, _, _)) = state.reservations.get(reservation)
                    else {
                        return Err(DurableRunError::FactContinuity(format!(
                            "{entry_kind} fact {} references unknown reservation {reservation:?}",
                            fact.identity
                        )));
                    };
                    let sent = state
                        .sent_by_reservation
                        .get(reservation)
                        .copied()
                        .unwrap_or(0);
                    let resolved = state
                        .settled_by_reservation
                        .get(reservation)
                        .copied()
                        .unwrap_or(0)
                        + state
                            .unknown_by_reservation
                            .get(reservation)
                            .copied()
                            .unwrap_or(0);
                    if sent < resolved + units {
                        return Err(DurableRunError::FactContinuity(format!(
                            "{entry_kind} fact {} resolves more units than reservation {reservation:?} has sent",
                            fact.identity
                        )));
                    }
                    let bucket = match entry_kind.as_str() {
                        RESOURCE_KIND_SETTLEMENT => &mut state.settled_by_reservation,
                        _ => &mut state.unknown_by_reservation,
                    };
                    Self::add_units(bucket, reservation, units, fact, &entry_kind)?;
                    let ledger_bucket = match entry_kind.as_str() {
                        RESOURCE_KIND_SETTLEMENT => &mut state.settled,
                        _ => &mut state.unknown,
                    };
                    Self::add_units(ledger_bucket, reservation_ledger, units, fact, &entry_kind)?;
                }
                other => {
                    return Err(DurableRunError::FactContinuity(format!(
                        "unknown resource entry kind {other:?}"
                    )));
                }
            }
        }
        Ok(state)
    }

    /// Adds `units` into one accounting bucket with an overflow check: a
    /// sum that would wrap `u64` is a fail-closed refusal, never a wrap.
    fn add_units(
        bucket: &mut BTreeMap<String, u64>,
        key: &str,
        units: u64,
        fact: &RecoveredFact,
        label: &str,
    ) -> Result<(), DurableRunError> {
        let entry = bucket.entry(key.to_owned()).or_insert(0);
        *entry = entry.checked_add(units).ok_or_else(|| {
            DurableRunError::FactContinuity(format!(
                "{} fact {} overflows the {} accounting",
                label, fact.identity, label
            ))
        })?;
        Ok(())
    }

    /// Open (unresolved) units per ledger id: reserved minus settled and
    /// unknown. Sent-but-unresolved units stay open.
    #[must_use]
    pub fn open_units(&self) -> BTreeMap<String, u64> {
        let mut open: BTreeMap<String, u64> = BTreeMap::new();
        for (ledger, total, _in_flight) in self.reservations.values() {
            *open.entry(ledger.clone()).or_insert(0) += total;
        }
        for (ledger, settled) in &self.settled {
            open.entry(ledger.clone())
                .and_modify(|value| *value -= settled);
        }
        for (ledger, unknown) in &self.unknown {
            open.entry(ledger.clone())
                .and_modify(|value| *value -= unknown);
        }
        open
    }

    /// Unresolved (sent but neither settled nor unknown) units of one
    /// reservation.
    #[must_use]
    pub fn unresolved_of(&self, reservation: &str) -> u64 {
        let sent = self
            .sent_by_reservation
            .get(reservation)
            .copied()
            .unwrap_or(0);
        let resolved = self
            .settled_by_reservation
            .get(reservation)
            .copied()
            .unwrap_or(0)
            + self
                .unknown_by_reservation
                .get(reservation)
                .copied()
                .unwrap_or(0);
        sent.saturating_sub(resolved)
    }

    /// In-flight (not yet sent) units of one reservation.
    #[must_use]
    pub fn in_flight_of(&self, reservation: &str) -> u64 {
        self.reservations
            .get(reservation)
            .map_or(0, |(_, _, in_flight)| *in_flight)
    }
}

/// The experimental resource ledger view, including historical provenance
/// summary numbers (aggregates, not per-request receipts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceLedgerView {
    /// Derived ledger state.
    pub state: ResourceLedgerState,
    /// Historical provider consumption, conservative aggregate.
    pub historical_provider_conservative_total: u64,
    /// Historical MCP tools/call consumption (Round28 evidence).
    pub historical_mcp_verified_total: u64,
    /// Round28 grant remainder; provenance only, never an authorization.
    pub round28_mcp_remaining_not_authorized: u64,
}

/// A live durable run store bound to one run. Holds the open write-capable
/// handle plus the re-verified sealed authority; every commit revalidates
/// both against live disk evidence.
#[derive(Debug)]
pub struct DurableRunStore {
    root: PathBuf,
    binding: DurableRunBinding,
    store: LocalDurableTransactionStore,
    state: ProtectedAppendState,
    authority: VerifiedLocalStoreAuthority,
    facts: Vec<RecoveredFact>,
    audit: FactStreamAudit,
    mirrored_turns: u64,
    journal_cursor: u64,
    /// Fail-closed latch: once a durable publication refuses, this handle's
    /// in-memory fact stream may diverge from the disk head (the protected
    /// append landed in memory but the generation never published). The
    /// handle refuses every further fact; a fresh `open` from disk is the
    /// only recovery path. This is what makes "commit failure = zero partial
    /// effect" observable at the mirror boundary.
    poisoned: Option<String>,
}

impl DurableRunStore {
    /// Opens (or creates) the durable store for one run under `root`.
    ///
    /// A fresh namespace goes through the P41 genesis admission (the request
    /// is pid-free and binds the sealed admission digests). An existing
    /// committed head goes through the P39/P40 protected bootstrap, and the
    /// persisted binding fact must match the supplied binding exactly — a
    /// mismatch refuses with [`DurableRunError::BindingMismatch`]. A legacy
    /// V0 head or a partial genesis is refused, never upgraded implicitly.
    ///
    /// # Errors
    /// [`DurableRunError`] for identity, binding, sandbox-state or backend
    /// failures.
    pub fn open(root: &Path, binding: &DurableRunBinding) -> Result<Self, DurableRunError> {
        // AF-WIN-05-CLOSURE: this is the product entry that *creates* a durable
        // run sandbox. The gate has to be here and not only on the store
        // primitives, because `resolve_contained_run_root` below creates the run
        // directory before anything else runs; a later refusal would leave an
        // empty run sandbox behind and a reviewer could not tell a refused run
        // from an interrupted one.
        af_audit_runtime::platform_authority::require_durable_execution_admission()
            .map_err(|denied| DurableRunError::WriterGuardUnavailable(denied.to_string()))?;
        let (_canonical_root, canonical) = resolve_contained_run_root(root, &binding.run_id, true)?;
        let request = binding.genesis_request();
        let pointer = canonical.join("commit.pointer");
        if !pointer.exists() {
            if !has_generations(&canonical) {
                return Self::admit_fresh(canonical, binding.clone(), &request);
            }
            if has_genesis_proof(&canonical) {
                return Err(DurableRunError::SandboxStateRefused(
                    "partial genesis present without a committed head; forward resume is not authorized here"
                        .into(),
                ));
            }
            return Err(DurableRunError::SandboxStateRefused(
                "generation files exist without a commit pointer or genesis proof".into(),
            ));
        }
        Self::reopen(canonical, binding.clone(), &request)
    }

    /// Opens a read-only view of an existing committed store. Recovery goes
    /// through the protected bootstrap; nothing is written and no business
    /// logic is invoked. Persisted binding facts must match the supplied
    /// binding.
    ///
    /// # Errors
    /// [`DurableRunError`] for identity, binding, sandbox-state or backend
    /// failures.
    pub fn open_view(
        root: &Path,
        binding: &DurableRunBinding,
    ) -> Result<DurableRunView, DurableRunError> {
        let (_canonical_root, canonical) =
            resolve_contained_run_root(root, &binding.run_id, false)?;
        if !canonical.join("commit.pointer").exists() {
            let observation = classify_v1_static(&canonical, &store_identity_for(&binding.run_id))
                .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
            return Err(DurableRunError::SandboxStateRefused(format!(
                "no committed head: {}",
                observation.verdict
            )));
        }
        let observation = bootstrap_observation(&canonical, &binding.run_id)?;
        let generation = observation.generation().unwrap_or(0);
        let state_revision = observation.state_revision().unwrap_or(0);
        let state = observation
            .state()
            .cloned()
            .ok_or_else(|| DurableRunError::Backend("bootstrap returned no state".into()))?;
        let indexed_transactions = observation
            .store_handle()
            .map_or(0, LocalDurableTransactionStore::indexed_transactions);
        let facts = recovered_facts(&state)?;
        let audit = verify_recovered_facts(&binding.run_id, &facts)?;
        let stored_binding = extract_binding_from_facts(&facts)?;
        if stored_binding.canonical_material() != binding.canonical_material() {
            return Err(DurableRunError::BindingMismatch(
                "persisted binding fact does not match the supplied admission binding".into(),
            ));
        }
        let ledger = ResourceLedgerState::from_facts(&facts)?;
        let status = status_from_parts(
            &canonical,
            binding,
            false,
            generation,
            state_revision,
            facts.len(),
            indexed_transactions,
            &facts,
            &ledger,
            &audit,
        );
        Ok(DurableRunView {
            binding: binding.clone(),
            status,
            facts,
        })
    }

    /// Opens a read-only view of an existing committed store without the
    /// caller presenting a binding: the binding fact recorded at run start
    /// is parsed back out of the store itself (its evidence digest was
    /// already verified during recovery). This is the Studio history-view
    /// path after a session was closed: facts and identity come from disk,
    /// nothing is re-executed, and execution restore stays BLOCKED.
    ///
    /// # Errors
    /// [`DurableRunError`] for identity, sandbox-state or backend failures.
    pub fn open_view_from_store(
        root: &Path,
        run_id: &str,
    ) -> Result<DurableRunView, DurableRunError> {
        let (_canonical_root, canonical) = resolve_contained_run_root(root, run_id, false)?;
        if !canonical.join("commit.pointer").exists() {
            let observation = classify_v1_static(&canonical, &store_identity_for(run_id))
                .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
            return Err(DurableRunError::SandboxStateRefused(format!(
                "no committed head: {}",
                observation.verdict
            )));
        }
        let observation = bootstrap_observation(&canonical, run_id)?;
        let generation = observation.generation().unwrap_or(0);
        let state_revision = observation.state_revision().unwrap_or(0);
        let state = observation
            .state()
            .cloned()
            .ok_or_else(|| DurableRunError::Backend("bootstrap returned no state".into()))?;
        let indexed_transactions = observation
            .store_handle()
            .map_or(0, LocalDurableTransactionStore::indexed_transactions);
        let facts = recovered_facts(&state)?;
        let audit = verify_recovered_facts(run_id, &facts)?;
        let binding = extract_binding_from_facts(&facts)?;
        let ledger = ResourceLedgerState::from_facts(&facts)?;
        let status = status_from_parts(
            &canonical,
            &binding,
            false,
            generation,
            state_revision,
            facts.len(),
            indexed_transactions,
            &facts,
            &ledger,
            &audit,
        );
        Ok(DurableRunView {
            binding,
            status,
            facts,
        })
    }

    /// Round31 authorized read-only historical open: verifies path containment,
    /// protected bootstrap, strict fact-stream integrity, AND explicit
    /// Session/Project ownership or a valid [`HistoricalAccessGrant`] before
    /// disclosing full persisted payloads.
    ///
    /// An ordinary session presenting only `run_id` for another session's run
    /// is refused with [`DurableRunError::AccessDenied`].
    ///
    /// # Errors
    /// [`DurableRunError`] on identity, containment, bootstrap, continuity,
    /// or access-authority refusal.
    pub fn open_view_authorized(
        root: &Path,
        run_id: &str,
        requester_session: Option<&str>,
        requester_project: Option<&str>,
        grant: Option<&HistoricalAccessGrant>,
    ) -> Result<DurableRunView, DurableRunError> {
        let view = Self::open_view_from_store(root, run_id)?;
        let authority = crate::durable_takeover::R32HostAuthority::open_for_run_root(root)
            .map_err(|error| DurableRunError::AccessDenied(error.to_string()))?;
        let binding_digest_hex = view.binding_digest_hex();
        if let Some(history) = view.history_r31() {
            verify_historical_access(
                &authority,
                run_id,
                &history.access,
                &binding_digest_hex,
                requester_session,
                requester_project,
                grant,
            )?;
            return Ok(view);
        }
        // Legacy Round29/30 stores carry no embedded Session/Project access
        // binding: require an explicit host grant for cross-process / foreign
        // session reads unless explicitly authorized.
        if let Some(grant) = grant
            && grant.grant_id == DURABLE_GRANT_R31_ID
            && grant.run_id == run_id
            && grant.store_identity == store_identity_for(run_id)
            && grant.scope == "read_only_history_replay"
            && !grant.token.is_empty()
        {
            let synthetic = HistoricalAccessBinding {
                session_id: grant.session_id.clone(),
                project_id: grant.project_id.clone(),
                scope: "legacy_store_readonly".to_owned(),
            };
            let expected = derive_historical_access_token(run_id, &synthetic, &binding_digest_hex);
            let expected_capability = authority.seal_historical_capability(
                run_id,
                &synthetic,
                &binding_digest_hex,
                &expected,
            );
            if grant.token == expected && grant.host_capability == expected_capability {
                return Ok(view);
            }
        }
        Err(DurableRunError::AccessDenied(format!(
            "legacy durable store for run {run_id:?} lacks session ownership binding; explicit historical access grant required"
        )))
    }

    fn admit_fresh(
        canonical: PathBuf,
        binding: DurableRunBinding,
        request: &GenesisRequest,
    ) -> Result<Self, DurableRunError> {
        let record = try_writer_record(&binding.run_id, "r29-genesis")?;
        let admission = admit_fresh_genesis(&canonical, request, record)
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        admission
            .publish(None)
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        Self::reopen(canonical, binding, request)
    }

    fn reopen(
        canonical: PathBuf,
        binding: DurableRunBinding,
        request: &GenesisRequest,
    ) -> Result<Self, DurableRunError> {
        let observation = bootstrap_observation(&canonical, &binding.run_id)?;
        let state = observation
            .state()
            .cloned()
            .ok_or_else(|| DurableRunError::Backend("bootstrap returned no state".into()))?;
        let store = observation
            .into_store_handle()
            .ok_or_else(|| DurableRunError::Backend("bootstrap returned no store handle".into()))?;
        let facts = recovered_facts(&state)?;
        // A store with committed generations must carry a matching binding
        // fact (r31.run_history or legacy r29.run_binding); a freshly
        // published genesis carries none yet.
        if !facts.is_empty() {
            let stored = extract_binding_from_facts(&facts)?;
            if stored.canonical_material() != binding.canonical_material() {
                return Err(DurableRunError::BindingMismatch(format!(
                    "persisted binding fact does not match the supplied admission binding (store {})",
                    store_identity_for(&binding.run_id)
                )));
            }
        }
        let authority = resolve_local_store_authority(&canonical, request)
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
        // Round30: every open strictly verifies the fact stream (sequential
        // continuity, digest recomputation, binding relations). A legacy
        // store passes as REFERENCE_ONLY with its summary cursors; an
        // authoritative store must satisfy the full rules or open refuses.
        let audit = verify_recovered_facts(&binding.run_id, &facts)?;
        let mirrored_turns = audit.mirrored_turns;
        let journal_cursor = audit.journal_cursor;
        Ok(Self {
            root: canonical,
            binding,
            store,
            state,
            authority,
            facts,
            audit,
            mirrored_turns,
            journal_cursor,
            poisoned: None,
        })
    }

    /// The binding this store was opened with.
    #[must_use]
    pub fn binding(&self) -> &DurableRunBinding {
        &self.binding
    }

    /// Facts recorded so far in this handle (kept current by every commit).
    #[must_use]
    pub fn facts(&self) -> &[RecoveredFact] {
        &self.facts
    }

    /// Read-only snapshot of the current durable status.
    #[must_use]
    pub fn status(&self) -> DurableStoreStatus {
        let ledger = ResourceLedgerState::from_facts(&self.facts).unwrap_or_default();
        status_from_parts(
            &self.root,
            &self.binding,
            true,
            self.store.generation(),
            self.store.revision(),
            self.facts.len(),
            self.store.indexed_transactions(),
            &self.facts,
            &ledger,
            &self.audit,
        )
    }

    /// Derives the experimental resource ledger view from persisted facts.
    pub fn resource_ledger_view(&self) -> Result<ResourceLedgerView, DurableRunError> {
        Ok(ResourceLedgerView {
            state: ResourceLedgerState::from_facts(&self.facts)?,
            historical_provider_conservative_total: HISTORICAL_PROVIDER_CONSERVATIVE_TOTAL,
            historical_mcp_verified_total: HISTORICAL_MCP_VERIFIED_TOTAL,
            round28_mcp_remaining_not_authorized: ROUND28_MCP_REMAINING_NOT_AUTHORIZED,
        })
    }

    /// Records the run binding fact. Called once right after a fresh genesis
    /// admission; on a reopened store the durable index classifies the
    /// identical fact as an idempotent replay (no second fact, no new
    /// generation).
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal.
    pub fn record_binding(&mut self) -> Result<DurableFactReceipt, DurableRunError> {
        let material = self.binding.canonical_material();
        let identity = format!("r29/{}/binding", self.binding.run_id);
        let receipt = self.append_fact(
            &identity,
            FACT_KIND_RUN_BINDING,
            &material,
            EVIDENCE_RUN_FACT,
        )?;
        Ok(receipt)
    }

    /// Mirrors one committed turn. The durable transaction identity derives
    /// from `(run, turn_no)`; the material covers the full fact content, so
    /// the P36 index classifies a repeated mirror as idempotent replay and a
    /// divergent mirror as a conflict (fail closed).
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or continuity violation.
    pub fn record_turn(
        &mut self,
        fact: &DurableTurnFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if fact.turn_no != self.mirrored_turns + 1 {
            return Err(DurableRunError::FactContinuity(format!(
                "expected turn {} next, got {}",
                self.mirrored_turns + 1,
                fact.turn_no
            )));
        }
        if let Some(first_new) = fact
            .journal_events
            .first()
            .map(|event| event.journal_seq)
            .or(fact.external_seq)
        {
            if self.journal_cursor > 0 && first_new <= self.journal_cursor {
                return Err(DurableRunError::FactContinuity(format!(
                    "turn {} re-covers committed seq {} (cursor {})",
                    fact.turn_no, first_new, self.journal_cursor
                )));
            }
        }
        let material = fact.canonical_material();
        let receipt = self.append_fact(
            &fact.identity(&self.binding.run_id),
            FACT_KIND_TURN_COMMIT,
            &material,
            EVIDENCE_RUN_FACT,
        )?;
        self.mirrored_turns = fact.turn_no;
        self.journal_cursor = fact.processed_seq;
        Ok(receipt)
    }

    /// Mirrors one checkpoint binding.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or cursor violation.
    pub fn record_checkpoint(
        &mut self,
        binding: &DurableCheckpointBinding,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if binding.journal_cursor > self.journal_cursor {
            return Err(DurableRunError::FactContinuity(format!(
                "checkpoint cursor {} is past the mirrored journal cursor {}",
                binding.journal_cursor, self.journal_cursor
            )));
        }
        let material = binding.canonical_material();
        self.append_fact(
            &binding.identity(&self.binding.run_id),
            FACT_KIND_CHECKPOINT_BINDING,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    // -- Round30 authoritative record paths ---------------------------------

    /// Ensures the store carries the Round30 store-format fact (the marker
    /// that turns strict verification on and the store into authoritative
    /// history). Idempotent: an existing identical fact is skipped, a
    /// different format fact is a refusal. This never rewrites or upgrades
    /// legacy facts — a store whose existing turns are Round29 summaries
    /// keeps them and stays REFERENCE_ONLY (the format fact is only minted
    /// on a fresh store, before any turn exists).
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or a conflicting format fact.
    pub fn ensure_store_format(&mut self) -> Result<DurableFactReceipt, DurableRunError> {
        let fact = DurableStoreFormatFact::for_run(&self.binding.run_id);
        let material = fact.canonical_material();
        if let Some(existing) = self
            .facts
            .iter()
            .find(|fact| fact.fact_kind == FACT_KIND_STORE_FORMAT)
        {
            if existing.material == material {
                return Ok(DurableFactReceipt {
                    identity: DurableStoreFormatFact::identity(&self.binding.run_id),
                    outcome: "IDEMPOTENT_REPLAY_EXISTING_COMMIT".to_owned(),
                    generation: self.store.generation(),
                    state_revision: self.store.revision(),
                });
            }
            return Err(DurableRunError::FactContinuity(
                "a different store format fact is already recorded".into(),
            ));
        }
        if !self.facts.is_empty() {
            // Legacy store with existing facts: minting the authoritative
            // marker now would make the old summaries claim full-fact
            // authority they do not carry. REFERENCE_ONLY is preserved.
            return Err(DurableRunError::FactContinuity(
                "store already holds legacy facts; it stays REFERENCE_ONLY and cannot adopt the authoritative format".into(),
            ));
        }
        let receipt = self.append_fact(
            &DurableStoreFormatFact::identity(&self.binding.run_id),
            FACT_KIND_STORE_FORMAT,
            &material,
            EVIDENCE_RUN_FACT,
        )?;
        Ok(receipt)
    }

    /// Whether this handle carries the authoritative Round30 format fact.
    #[must_use]
    pub const fn authoritative(&self) -> bool {
        self.audit.authoritative
    }

    /// Mirrors one committed turn as a **full** Round30 fact: complete
    /// envelopes with payload material, decision identities, command
    /// identities and commit relations, in one atomically published durable
    /// transaction. Continuity is verified before the append: the turn must
    /// be exactly the next ordinal and its envelopes must continue the
    /// verified journal cursor.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or continuity violation.
    pub fn record_turn_full(
        &mut self,
        fact: &DurableFullTurnFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.authoritative {
            return Err(DurableRunError::FactContinuity(
                "a full turn fact requires the authoritative Round30 store format".into(),
            ));
        }
        if fact.turn_no != self.mirrored_turns + 1 {
            return Err(DurableRunError::FactContinuity(format!(
                "expected turn {} next, got {}",
                self.mirrored_turns + 1,
                fact.turn_no
            )));
        }
        // Envelope continuity against the verified cursor: exactly the next
        // seqs, or no envelopes (a scheduling turn keeps the cursor).
        for (offset, envelope) in fact.envelopes.iter().enumerate() {
            let expected_seq = self.journal_cursor + 1 + u64::try_from(offset).unwrap_or(u64::MAX);
            if envelope.journal_seq != expected_seq {
                return Err(DurableRunError::FactContinuity(format!(
                    "turn {} envelope seq {} breaks journal continuity (expected {expected_seq})",
                    fact.turn_no, envelope.journal_seq
                )));
            }
        }
        let last_envelope_seq = fact
            .envelopes
            .last()
            .map_or(self.journal_cursor, |envelope| envelope.journal_seq);
        if fact.processed_seq != last_envelope_seq {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {} processed seq {} does not match its last envelope seq {last_envelope_seq}",
                fact.turn_no, fact.processed_seq
            )));
        }
        if let Some(external) = fact.external_seq
            && fact
                .envelopes
                .first()
                .is_none_or(|first| first.journal_seq != external)
        {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {} names external seq {external} but its first envelope is not that fact",
                fact.turn_no
            )));
        }
        let material = fact.canonical_material();
        let receipt = self.append_fact(
            &fact.identity(&self.binding.run_id),
            FACT_KIND_TURN_FULL,
            &material,
            EVIDENCE_RUN_FACT,
        )?;
        self.mirrored_turns = fact.turn_no;
        self.journal_cursor = fact.processed_seq;
        Ok(receipt)
    }

    /// Mirrors one Round30 checkpoint binding (run/epoch/turn/cursor/anchor/
    /// pins/projection). The checkpoint is a derived cache: the binding is
    /// verified against the mirrored turns before it lands.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or cursor violation.
    pub fn record_checkpoint_v2(
        &mut self,
        binding: &DurableCheckpointBindingV2,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.authoritative {
            return Err(DurableRunError::FactContinuity(
                "a v2 checkpoint binding requires the authoritative Round30 store format".into(),
            ));
        }
        if binding.run_id != self.binding.run_id {
            return Err(DurableRunError::FactContinuity(
                "checkpoint binding names a different run".into(),
            ));
        }
        if binding.journal_cursor > self.journal_cursor {
            return Err(DurableRunError::FactContinuity(format!(
                "checkpoint cursor {} is past the mirrored journal cursor {}",
                binding.journal_cursor, self.journal_cursor
            )));
        }
        if binding.turn_no > self.mirrored_turns {
            return Err(DurableRunError::FactContinuity(format!(
                "checkpoint turn {} is past the mirrored turns {}",
                binding.turn_no, self.mirrored_turns
            )));
        }
        let material = binding.canonical_material();
        self.append_fact(
            &binding.identity(),
            FACT_KIND_CHECKPOINT_V2,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Records one runtime effect fact derived **only** from real dispatch
    /// or completion evidence of the run driver. The same (invocation,
    /// attempt, phase) always maps to the same durable identity: a repeated
    /// record is a durable idempotent replay, and the latched outcome means
    /// the material is deterministic — so a divergent record is a backend
    /// conflict and fails closed.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or a malformed phase.
    pub fn record_effect_runtime(
        &mut self,
        fact: &DurableEffectRuntimeFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.authoritative {
            return Err(DurableRunError::FactContinuity(
                "a runtime effect fact requires the authoritative Round30 store format".into(),
            ));
        }
        if fact.phase != "dispatch" && fact.phase != "receipt" {
            return Err(DurableRunError::LedgerRefused(format!(
                "unknown runtime effect phase {:?}",
                fact.phase
            )));
        }
        let material = fact.canonical_material();
        self.append_fact(
            &fact.identity(&self.binding.run_id),
            fact.fact_kind(),
            &material,
            evidence_kind_for_effect(fact.phase),
        )
    }

    /// Records one authorization-consumption entry under the experimental
    /// ledger rules. All quota state derives from persisted facts, so a
    /// reopened store keeps the same remaining quota (reopen never refreshes
    /// a grant) and a duplicate settlement is refused.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or ledger rule violation.
    pub fn record_resource(
        &mut self,
        entry: &DurableResourceEntry,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !matches!(
            entry.kind.as_str(),
            RESOURCE_KIND_GRANT
                | RESOURCE_KIND_BATCH
                | RESOURCE_KIND_RESERVATION
                | RESOURCE_KIND_SEND
                | RESOURCE_KIND_SETTLEMENT
                | RESOURCE_KIND_UNKNOWN
        ) {
            return Err(DurableRunError::LedgerRefused(format!(
                "unknown resource entry kind {:?}",
                entry.kind
            )));
        }
        let ledger = ResourceLedgerState::from_facts(&self.facts)?;
        match entry.kind.as_str() {
            RESOURCE_KIND_GRANT => {
                if entry.units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "a grant must carry positive units".into(),
                    ));
                }
                let duplicate = self.facts.iter().any(|fact| {
                    fact.fact_kind == entry.fact_kind()
                        && DurableResourceEntry::parsed(&fact.material).is_some_and(
                            |(kind, ledger, _, _, _)| {
                                kind == RESOURCE_KIND_GRANT && ledger == entry.ledger_id
                            },
                        )
                });
                if duplicate {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "grant {:?} is already admitted in this store; a grant may never be re-admitted through a new session",
                        entry.ledger_id
                    )));
                }
            }
            RESOURCE_KIND_BATCH => {
                let Some(grant) = &entry.reference else {
                    return Err(DurableRunError::LedgerRefused(
                        "a batch must reference its grant".into(),
                    ));
                };
                if !ledger.granted.contains_key(grant) {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "batch references unknown grant {grant:?}"
                    )));
                }
                if entry.units == 0 {
                    return Err(DurableRunError::LedgerRefused(
                        "a batch must carry positive units".into(),
                    ));
                }
                // Checked arithmetic: a batch that would overflow the
                // grant's unit accounting is refused, never wrapped.
                let granted = ledger.granted.get(grant).copied().unwrap_or(0);
                if granted.checked_add(entry.units).is_none() {
                    return Err(DurableRunError::LedgerRefused(
                        "batch units overflow the grant accounting".into(),
                    ));
                }
            }
            RESOURCE_KIND_RESERVATION => {
                let granted = ledger.granted.get(&entry.ledger_id).copied().unwrap_or(0);
                let open = ledger
                    .open_units()
                    .get(&entry.ledger_id)
                    .copied()
                    .unwrap_or(0);
                // Checked arithmetic: a units value that would overflow the
                // open-units accounting is refused, never wrapped.
                let requested = open.checked_add(entry.units).ok_or_else(|| {
                    DurableRunError::LedgerRefused(
                        "reservation units overflow the ledger accounting".into(),
                    )
                })?;
                if requested > granted {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "ledger {:?} has {granted} granted units; {open} already open plus {} requested exceeds it",
                        entry.ledger_id, entry.units
                    )));
                }
            }
            RESOURCE_KIND_SEND | RESOURCE_KIND_SETTLEMENT | RESOURCE_KIND_UNKNOWN => {
                let Some(reservation) = &entry.reference else {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "a {} entry must reference its reservation",
                        entry.kind
                    )));
                };
                let Some((reservation_ledger, _, _)) = ledger.reservations.get(reservation) else {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "references unknown reservation {reservation:?}"
                    )));
                };
                if reservation_ledger != &entry.ledger_id {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "cross-ledger reference refused: reservation {reservation:?} belongs to {reservation_ledger:?}, not {:?}",
                        entry.ledger_id
                    )));
                }
                // A send draws the reservation's in-flight allowance; a
                // settlement or unknown resolves already-sent units.
                let allowance = match entry.kind.as_str() {
                    RESOURCE_KIND_SEND => ledger.in_flight_of(reservation),
                    _ => ledger.unresolved_of(reservation),
                };
                if allowance < entry.units {
                    return Err(DurableRunError::LedgerRefused(format!(
                        "reservation {reservation:?} has {allowance} {} units; {} requested exceeds it",
                        match entry.kind.as_str() {
                            RESOURCE_KIND_SEND => "in-flight",
                            _ => "unresolved",
                        },
                        entry.units
                    )));
                }
            }
            _ => unreachable!("kind vocabulary checked above"),
        }
        let ordinal = self
            .facts
            .iter()
            .filter(|fact| fact.fact_kind == entry.fact_kind())
            .filter_map(|fact| {
                fact.identity
                    .rsplit('/')
                    .next()
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0)
            + 1;
        let material = entry.canonical_material();
        let receipt = self.append_fact(
            &entry.identity(&self.binding.run_id, ordinal),
            &entry.fact_kind(),
            &material,
            evidence_kind_for_resource(&entry.kind),
        )?;
        Ok(receipt)
    }

    /// Records one effect dispatch/receipt fact. A repeated (invocation,
    /// attempt, phase) maps to the same durable identity: the backend index
    /// returns the idempotent replay and no second fact is created. A
    /// different request digest under the same identity is a durable
    /// conflict and fails closed.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal.
    pub fn record_effect(
        &mut self,
        entry: &DurableEffectEntry,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if entry.phase != "dispatch" && entry.phase != "receipt" {
            return Err(DurableRunError::LedgerRefused(format!(
                "unknown effect phase {:?}",
                entry.phase
            )));
        }
        let material = entry.canonical_material();
        self.append_fact(
            &entry.identity(&self.binding.run_id),
            &entry.fact_kind(),
            &material,
            evidence_kind_for_effect(&entry.phase),
        )
    }

    // -- internals ---------------------------------------------------------

    // Why the general append instead of the protected permit path: the
    // store's payload is cumulative across generations, and the P36
    // cross-transaction permit-reuse rule (DTI-012) refuses a candidate
    // whose consumed permits overlap any earlier transaction's new
    // permits — exactly what a cumulative consumption ledger does. The
    // admitted backend fixtures therefore keep records/permits at the
    // payload level disjoint, which cannot hold a growing fact history.
    // Round29+ facts ride the general (non-protected-category) stream
    // append — same chain, CAS and idempotency rules, zero permit consumption —
    // and every durable publication stays gated by the sealed P43 store
    // authority, the P35 writer lock and the P36 disk-head CAS.
    // -- Round31 reversible authoritative record paths -----------------------

    /// Ensures the store carries the Round31 reversible store-format fact
    /// (`r31.store_format`, v2). Never upgrades or rewrites legacy R29/R30
    /// stores — a store carrying pre-R31 facts refuses to adopt R31 format.
    ///
    /// # Errors
    /// [`DurableRunError`] on backend refusal or legacy-store conflict.
    pub fn ensure_r31_store_format(&mut self) -> Result<DurableFactReceipt, DurableRunError> {
        let fact = DurableStoreFormatR31::for_run(&self.binding.run_id);
        let material = fact.canonical_material();
        if let Some(existing) = self
            .facts
            .iter()
            .find(|fact| fact.fact_kind == FACT_KIND_R31_FORMAT)
        {
            if existing.material == material {
                return Ok(DurableFactReceipt {
                    identity: DurableStoreFormatR31::identity(&self.binding.run_id),
                    outcome: "IDEMPOTENT_REPLAY_EXISTING_COMMIT".to_owned(),
                    generation: self.store.generation(),
                    state_revision: self.store.revision(),
                });
            }
            return Err(DurableRunError::FactConflict(
                "a different r31 store format fact is already recorded".into(),
            ));
        }
        if !self.facts.is_empty() {
            return Err(DurableRunError::FactContinuity(
                "store already holds pre-Round31 facts; historical records are preserved and never auto-upgraded".into(),
            ));
        }
        self.append_fact(
            &DurableStoreFormatR31::identity(&self.binding.run_id),
            FACT_KIND_R31_FORMAT,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Whether this handle carries the Round31 reversible recoverable format.
    #[must_use]
    pub const fn recoverable_semantic_replay(&self) -> bool {
        self.audit.recoverable_semantic_replay
    }

    /// Records the full Round31 historical materials + session/project access
    /// binding (`r31.run_history`).
    pub fn record_r31_history(
        &mut self,
        history: &DurableRunHistoryR31,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.recoverable_semantic_replay {
            return Err(DurableRunError::FactContinuity(
                "r31.run_history requires the r31.store_format v2 store format".into(),
            ));
        }
        if history.binding.canonical_material() != self.binding.canonical_material() {
            return Err(DurableRunError::BindingMismatch(
                "r31.run_history binding disagrees with the store's opened binding".into(),
            ));
        }
        let material = history.canonical_material()?;
        self.append_fact(
            &history.identity(),
            FACT_KIND_R31_HISTORY,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Atomically commits one complete reversible Round31 turn fact
    /// (`r31.turn`): Journal envelopes + Decisions + full Command payloads &
    /// Outbox state + state_version + optional reversible Checkpoint snapshot.
    /// All pre-commit validation runs BEFORE touching stream state or disk.
    pub fn record_r31_turn(
        &mut self,
        fact: &DurableTurnFactR31,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.recoverable_semantic_replay {
            return Err(DurableRunError::FactContinuity(
                "r31.turn requires the r31.store_format v2 store format".into(),
            ));
        }
        if fact.run_id != self.binding.run_id {
            return Err(DurableRunError::FactContinuity(format!(
                "r31.turn run_id {:?} does not match store run {:?}",
                fact.run_id, self.binding.run_id
            )));
        }
        let material = fact.canonical_material()?;
        let receipt = self.append_fact(
            &fact.identity(),
            FACT_KIND_R31_TURN,
            &material,
            EVIDENCE_RUN_FACT,
        )?;
        self.mirrored_turns = self.audit.mirrored_turns;
        self.journal_cursor = self.audit.journal_cursor;
        Ok(receipt)
    }

    /// Records one standalone reversible Round31 checkpoint snapshot
    /// (`r31.checkpoint`), pre-validated against the complete verified turn
    /// history and journal anchors before touching disk.
    pub fn record_r31_checkpoint(
        &mut self,
        fact: &DurableCheckpointFactR31,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.recoverable_semantic_replay {
            return Err(DurableRunError::FactContinuity(
                "r31.checkpoint requires the r31.store_format v2 store format".into(),
            ));
        }
        let material = fact.canonical_material()?;
        self.append_fact(
            &fact.identity(),
            FACT_KIND_R31_CHECKPOINT,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Records one Round31 runtime effect dispatch or receipt fact
    /// (`r31.effect_dispatch` / `r31.effect_receipt`), pre-validated to bind a
    /// previously committed Outbox `CommandId`.
    pub fn record_r31_effect(
        &mut self,
        fact: &DurableEffectRuntimeFactR31,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.recoverable_semantic_replay {
            return Err(DurableRunError::FactContinuity(
                "r31 effect fact requires the r31.store_format v2 store format".into(),
            ));
        }
        let material = fact.canonical_material()?;
        self.append_fact(
            &fact.identity(),
            fact.fact_kind(),
            &material,
            evidence_kind_for_effect(&fact.phase),
        )
    }

    /// Records the R32 genesis execution dependency seal.
    pub(crate) fn record_r32_execution_seal(
        &mut self,
        seal: &crate::durable_takeover::R32ExecutionSeal,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        let material = seal.canonical_material()?;
        self.append_fact(
            &seal.identity(),
            crate::durable_takeover::FACT_KIND_R32_EXECUTION_SEAL,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Records an initial/takeover owner acquisition after all admission and
    /// old-owner release checks have succeeded.
    pub(crate) fn record_r32_owner(
        &mut self,
        owner: &crate::durable_takeover::R32OwnerFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        let material = owner.canonical_material()?;
        self.append_fact(
            &owner.identity(),
            crate::durable_takeover::FACT_KIND_R32_OWNER_ACQUIRE,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Records a controlled, resource-quiescent owner release.
    pub(crate) fn record_r32_release(
        &mut self,
        release: &crate::durable_takeover::R32OwnerReleaseFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        let material = release.canonical_material()?;
        self.append_fact(
            &release.identity(),
            crate::durable_takeover::FACT_KIND_R32_OWNER_RELEASE,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Atomically commits one complete R31 turn and its R32 owner/fence
    /// witness in one P36 transaction.
    pub(crate) fn record_r32_turn(
        &mut self,
        fact: &DurableTurnFactR31,
        authority: &crate::durable_takeover::R32TurnAuthorityFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if !self.audit.recoverable_semantic_replay || fact.run_id != self.binding.run_id {
            return Err(DurableRunError::FactContinuity(
                "R32 turn requires the matching R31 recoverable store".into(),
            ));
        }
        let turn_material = fact.canonical_material()?;
        if authority.turn_fact_digest_hex != fact_digest(&turn_material) {
            return Err(DurableRunError::FactContinuity(
                "R32 turn witness does not bind the exact R31 turn material".into(),
            ));
        }
        let authority_material = authority.canonical_material()?;
        self.append_facts(&[
            (
                &fact.identity(),
                FACT_KIND_R31_TURN,
                &turn_material,
                EVIDENCE_RUN_FACT,
            ),
            (
                &authority.identity(),
                crate::durable_takeover::FACT_KIND_R32_TURN_AUTHORITY,
                &authority_material,
                EVIDENCE_RUN_FACT,
            ),
        ])
    }

    /// Persists one R32 occupancy/dispatch/no-send/release/receipt transition.
    pub fn record_r32_effect(
        &mut self,
        effect: &crate::durable_takeover::R32EffectFact,
    ) -> Result<DurableFactReceipt, DurableRunError> {
        let material = effect.canonical_material()?;
        self.append_fact(
            &effect.identity(),
            effect.fact_kind()?,
            &material,
            EVIDENCE_RUN_FACT,
        )
    }

    /// Returns the fully relation-verified R32 state of this handle.
    pub(crate) fn r32_state(
        &self,
    ) -> Result<crate::durable_takeover::R32FactState, DurableRunError> {
        crate::durable_takeover::verify_r32_facts(&self.binding.run_id, &self.facts)
    }

    /// Revalidates one Worker dispatch permit under the same P35 exclusive
    /// boundary used by turn/effect commits. Only lock contention receives a
    /// bounded yield/retry; stale owner/facts fail immediately with no business retry.
    pub fn validate_r32_job_authority(
        &mut self,
        expected_owner_generation: u64,
        expected_owner_id: &str,
        expected_dispatch_digest: &str,
        expected_closure_digest: &str,
    ) -> Result<(), DurableRunError> {
        let serializer = r32_commit_mutex(&self.root);
        let _serialization = serializer.lock().map_err(|_| {
            DurableRunError::Backend("R32 Worker authority serializer poisoned".into())
        })?;
        let mut last_contention = None;
        for attempt in 0..32 {
            match self.try_writer_guard("r32-worker-pickup") {
                Ok(guard) => {
                    if let Some(state) = self
                        .store
                        .recover_current_state_under_writer(&guard)
                        .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?
                    {
                        let facts = recovered_facts(&state)?;
                        let audit = verify_recovered_facts(&self.binding.run_id, &facts)?;
                        self.state = state;
                        self.facts = facts;
                        self.audit = audit;
                    }
                    drop(guard);
                    let state = self.r32_state()?;
                    let owner = state.current_owner().ok_or_else(|| {
                        DurableRunError::FactContinuity("Worker owner missing".into())
                    })?;
                    if state.current_owner_released()
                        || owner.owner_generation != expected_owner_generation
                        || owner.owner_id != expected_owner_id
                        || owner.execution_closure_digest != expected_closure_digest
                    {
                        return Err(DurableRunError::FactContinuity(
                            "r32_worker_authority_stale_owner".into(),
                        ));
                    }
                    let dispatch = state
                        .effects
                        .iter()
                        .find(|effect| {
                            effect.phase == "dispatch"
                                && effect.digest().ok().as_deref() == Some(expected_dispatch_digest)
                        })
                        .ok_or_else(|| {
                            DurableRunError::FactContinuity(
                                "r32_worker_authority_dispatch_missing".into(),
                            )
                        })?;
                    if dispatch.owner_generation != expected_owner_generation
                        || dispatch.owner_id != expected_owner_id
                        || dispatch.execution_closure_digest != expected_closure_digest
                        || state.effects.iter().any(|effect| {
                            matches!(effect.phase.as_str(), "not_sent" | "receipt")
                                && effect.occupancy_ordinal == dispatch.occupancy_ordinal
                                && effect.delivery_id == dispatch.delivery_id
                                && effect.occurrence == dispatch.occurrence
                                && effect.attempt == dispatch.attempt
                        })
                    {
                        return Err(DurableRunError::FactContinuity(
                            "r32_worker_authority_dispatch_closed_or_mismatched".into(),
                        ));
                    }
                    return Ok(());
                }
                Err(DurableRunError::WriterGuardUnavailable(detail)) if attempt < 31 => {
                    last_contention = Some(detail);
                    std::thread::yield_now();
                }
                Err(error) => return Err(error),
            }
        }
        Err(DurableRunError::WriterGuardUnavailable(
            last_contention.unwrap_or_else(|| "Worker authority lock retries exhausted".into()),
        ))
    }

    /// Returns the recorded Round31 historical materials if present.
    #[must_use]
    pub fn history_r31(&self) -> Option<DurableRunHistoryR31> {
        self.facts
            .iter()
            .find(|fact| fact.fact_kind == FACT_KIND_R31_HISTORY)
            .and_then(|fact| parse_r31_history(&fact.material).ok())
    }

    /// Returns the binding digest used for historical access grant issuance.
    #[must_use]
    pub fn binding_digest_hex(&self) -> String {
        fact_digest(&self.binding.canonical_material())
    }

    /// Returns the sandbox canonical root path of this store.
    #[must_use]
    pub fn root_path(&self) -> &Path {
        &self.root
    }

    /// Round31 pre-commit-validated, zero-partial-mutation durable append:
    ///
    /// 1. Idempotency / conflict check FIRST (same identity + same material →
    ///    idempotent replay without touching disk; same identity + different
    ///    material → `FactConflict` before touching stream or disk).
    /// 2. Complete pre-commit validation: builds the candidate fact row and
    ///    runs full [`verify_recovered_facts`] (and resource-ledger checks for
    ///    resource facts) BEFORE cloning/mutating the stream or touching disk.
    /// 3. Clones `self.state` (never `std::mem::replace` into an empty
    ///    placeholder!) so a `stream.append` refusal can NEVER lose the
    ///    original stream state.
    /// 4. Acquires the P35 writer guard via `try_writer_guard` (returns a
    ///    clean [`DurableRunError::WriterGuardUnavailable`], never panics).
    /// 5. Atomically commits via P43+P36 `commit_with_local_store_authority`.
    ///    If disk commit fails, `self.state`, `self.facts`, `self.audit`, AND
    ///    disk remain 100% consistent with pre-call state (no partial commit,
    ///    no poison mask needed).
    /// 6. ONLY after P36 disk commit succeeds does memory state (`self.state`,
    ///    `self.facts`, `self.audit`) advance.
    fn append_fact(
        &mut self,
        identity: &str,
        fact_kind: &str,
        material: &str,
        evidence: (&str, &str),
    ) -> Result<DurableFactReceipt, DurableRunError> {
        self.append_facts(&[(identity, fact_kind, material, evidence)])
    }

    /// Atomically appends one or more related fact records in a single P36
    /// transaction. R32 uses this for the complete R31 turn plus its owner
    /// witness: neither record is independently publishable.
    #[allow(clippy::type_complexity)]
    fn append_facts(
        &mut self,
        writes: &[(&str, &str, &str, (&str, &str))],
    ) -> Result<DurableFactReceipt, DurableRunError> {
        if writes.is_empty() {
            return Err(DurableRunError::FactContinuity(
                "empty durable fact batch".into(),
            ));
        }
        if let Some(reason) = &self.poisoned {
            return Err(DurableRunError::Backend(format!(
                "handle_poisoned_after_failed_publication_{reason}"
            )));
        }
        let serializer = r32_commit_mutex(&self.root);
        let _serialization = serializer
            .lock()
            .map_err(|_| DurableRunError::Backend("R32 commit serializer poisoned".into()))?;
        // Hold P35 before classification, then reload the current committed
        // facts under that guard. A stale handle therefore cannot confuse a
        // cross-process conflict with an idempotent replay.
        let mut guard_attempts = 0usize;
        let guard = loop {
            match self.try_writer_guard("r32-commit") {
                Ok(guard) => break guard,
                Err(DurableRunError::WriterGuardUnavailable(_)) if guard_attempts < 32 => {
                    guard_attempts += 1;
                    std::thread::yield_now();
                }
                Err(error) => return Err(error),
            }
        };
        if let Some(state) = self
            .store
            .recover_current_state_under_writer(&guard)
            .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?
        {
            let facts = recovered_facts(&state)?;
            let audit = verify_recovered_facts(&self.binding.run_id, &facts)?;
            self.state = state;
            self.facts = facts;
            self.audit = audit;
            self.mirrored_turns = self.audit.mirrored_turns;
            self.journal_cursor = self.audit.journal_cursor;
        }
        let batch_identity = if writes.len() == 1 {
            writes[0].0.to_owned()
        } else {
            fact_digest(
                &writes
                    .iter()
                    .map(|write| frame_part(write.0))
                    .collect::<String>(),
            )
        };
        let mut new_writes = 0usize;
        for (identity, fact_kind, material, _) in writes {
            if let Some(existing) = self.facts.iter().find(|fact| fact.identity == *identity) {
                if existing.fact_kind != *fact_kind || existing.material != *material {
                    return Err(DurableRunError::FactConflict(format!(
                        "fact identity {identity:?} already committed with different kind/material"
                    )));
                }
            } else {
                new_writes += 1;
            }
        }
        if new_writes == 0 {
            return Ok(DurableFactReceipt {
                identity: batch_identity,
                outcome: "IDEMPOTENT_REPLAY_EXISTING_COMMIT".to_owned(),
                generation: self.store.generation(),
                state_revision: self.store.revision(),
            });
        }
        if new_writes != writes.len() {
            return Err(DurableRunError::FactContinuity(
                "partial durable fact batch already exists; refusing a second commit".into(),
            ));
        }

        // Stage all records on one clone of the freshly recovered stream.
        let (mut next_stream, next_ledger) = self.state.clone().into_parts();
        let mut candidate_facts = self.facts.clone();
        for (identity, fact_kind, material, evidence) in writes {
            let digest = fact_digest(material);
            let reference = PrimaryEvidenceRef::new(evidence.0, evidence.1, material, &digest)
                .map_err(|error| DurableRunError::Backend(format!("evidence_ref_{error}")))?;
            let record = AuditRecordCore {
                record_type: FACT_RECORD_TYPE.to_string(),
                primary_evidence_refs: vec![reference],
                narrative_category: (*fact_kind).to_owned(),
                idempotency_key: (*identity).to_owned(),
            };
            let expected_head = next_stream.head();
            let appended = next_stream
                .append(expected_head.as_ref(), "af-r29-writer", record)
                .map_err(|error| DurableRunError::Backend(format!("stream_append_{error}")))?;
            candidate_facts.push(RecoveredFact {
                stream_seq: appended.envelope.seq.raw(),
                fact_kind: (*fact_kind).to_owned(),
                identity: (*identity).to_owned(),
                material: (*material).to_owned(),
                record_digest_hex: appended.digest.as_hex().to_string(),
            });
        }
        let next_state = ProtectedAppendState::new(next_stream, next_ledger);
        let candidate_audit = verify_recovered_facts(&self.binding.run_id, &candidate_facts)?;
        if writes
            .iter()
            .any(|write| write.1.starts_with(FACT_KIND_RESOURCE_PREFIX))
        {
            let _ = ResourceLedgerState::from_facts(&candidate_facts)?;
        }
        let expected_revision = Some(self.store.revision());

        // Step 5 — authorized atomic P43+P36 disk commit on `next_state`.
        // `self.state` and `self.facts` are STILL untouched if this fails!
        let receipt = self
            .store
            .commit_with_local_store_authority(
                &self.authority,
                &guard,
                &next_state,
                &batch_identity,
                expected_revision,
                DURABLE_INITIAL_EPOCH,
            )
            .map_err(|error: DurableTransactionError| {
                DurableRunError::Backend(error.code().to_owned())
            });
        drop(guard);
        let receipt = receipt?;

        // Step 6 — disk commit succeeded; publish into handle memory state.
        if receipt.outcome.as_str() == "ORIGINAL_COMMIT" {
            self.state = next_state;
            self.facts = candidate_facts;
            self.audit = candidate_audit;
            self.mirrored_turns = self.audit.mirrored_turns;
            self.journal_cursor = self.audit.journal_cursor;
        }
        Ok(DurableFactReceipt {
            identity: batch_identity,
            outcome: receipt.outcome.as_str().to_string(),
            generation: receipt.generation,
            state_revision: receipt.state_revision,
        })
    }

    fn try_writer_guard(&self, label: &str) -> Result<LocalKernelWriterGuard, DurableRunError> {
        let record = try_writer_record(&self.binding.run_id, label)?;
        LocalKernelWriterGuard::acquire(&self.root, record).map_err(|error| {
            DurableRunError::WriterGuardUnavailable(format!(
                "kernel writer guard unavailable: {error:?}"
            ))
        })
    }
}

// -- helpers --------------------------------------------------------------

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

/// Evidence inventory row used for run/turn/checkpoint facts: the ownership
/// and fence evidence row of the committed durability plane.
const EVIDENCE_RUN_FACT: (&str, &str) = (
    "RunOwnershipAndFenceEvidence",
    "af-durability / af-coordination-runtime",
);

fn evidence_kind_for_resource(kind: &str) -> (&'static str, &'static str) {
    match kind {
        RESOURCE_KIND_GRANT | RESOURCE_KIND_BATCH => ("EffectGrant", "af-effect-runtime"),
        RESOURCE_KIND_RESERVATION | RESOURCE_KIND_SETTLEMENT => {
            ("BudgetUsageEvidence", "af-effect-runtime")
        }
        RESOURCE_KIND_SEND => ("ProviderDispatchRecord", "af-effect-runtime"),
        _ => ("EffectReceipt", "af-effect-runtime"),
    }
}

fn evidence_kind_for_effect(phase: &str) -> (&'static str, &'static str) {
    if phase == "dispatch" {
        ("ProviderDispatchRecord", "af-effect-runtime")
    } else {
        ("EffectReceipt", "af-effect-runtime")
    }
}

/// Parses a binding fact's canonical material back into the binding. The
/// Round30 layout is the framed encoding; the Round29 pipe-joined layout is
/// still parsed for reference-only history (never re-bound to a live run
/// genesis, whose digest domain changed with the framing).
#[allow(clippy::many_single_char_names)]
fn parse_binding_material(material: &str) -> Option<DurableRunBinding> {
    if let Some((marker, fields)) = parse_framed_material(material)
        && marker == "r30binding"
        && fields.len() == 12
    {
        return Some(DurableRunBinding {
            run_id: fields[0].clone(),
            workflow: fields[1].clone(),
            plan_digest_hex: fields[2].clone(),
            ir_digest_hex: fields[3].clone(),
            lock_graph_digest_hex: fields[4].clone(),
            reducer_revision: fields[5].clone(),
            semantics_version: fields[6].clone(),
            max_task_attempts: fields[7].parse().ok()?,
            component_contract_pins: fields[8]
                .split(';')
                .filter(|pin| !pin.is_empty())
                .map(str::to_owned)
                .collect(),
            resolution_snapshot: fields[9].clone(),
            invocation_policy_digest: fields[10].clone(),
            inputs_digest_hex: fields[11].clone(),
        });
    }
    // Legacy Round29 pipe-joined material (reference-only stores).
    let parts = material.split('|').collect::<Vec<_>>();
    if parts.len() != 13 || parts[0] != "binding" {
        return None;
    }
    let max_task_attempts = parts[8].parse::<u32>().ok()?;
    let component_contract_pins: Vec<String> = parts[9]
        .split(';')
        .filter(|pin| !pin.is_empty())
        .map(str::to_owned)
        .collect();
    Some(DurableRunBinding {
        run_id: parts[1].to_owned(),
        workflow: parts[2].to_owned(),
        plan_digest_hex: parts[3].to_owned(),
        ir_digest_hex: parts[4].to_owned(),
        lock_graph_digest_hex: parts[5].to_owned(),
        reducer_revision: parts[6].to_owned(),
        semantics_version: parts[7].to_owned(),
        max_task_attempts,
        component_contract_pins,
        resolution_snapshot: parts[10].to_owned(),
        invocation_policy_digest: parts[11].to_owned(),
        inputs_digest_hex: parts[12].to_owned(),
    })
}

fn validate_run_id(run_id: &str) -> Result<(), DurableRunError> {
    // Round30 hardening: besides separators and control characters, the
    // relative-path forms `.` and `..` are rejected so a run id can never
    // name the sandbox root itself or a sibling directory.
    if run_id.is_empty()
        || run_id == "."
        || run_id == ".."
        || run_id.len() > 96
        || run_id
            .chars()
            .any(|ch| matches!(ch, '/' | '\\' | '\0' | '\n' | '\r') || ch.is_control())
    {
        return Err(DurableRunError::RunIdentityRejected(format!(
            "run id {run_id:?} cannot name a durable sandbox or lock record"
        )));
    }
    Ok(())
}

/// Public run-identity authority check for RPC-facing callers: the same
/// rules the store applies, evaluated before any path is touched.
///
/// # Errors
/// [`DurableRunError::RunIdentityRejected`] on an unusable id.
pub fn validate_run_id_for_caller(run_id: &str) -> Result<(), DurableRunError> {
    validate_run_id(run_id)
}

/// Resolves and contains the per-run sandbox: the canonicalized run
/// directory must be a direct child of the canonicalized approved root. A
/// symlinked run directory that escapes the root is refused before any file
/// inside it is read or written.
fn resolve_contained_run_root(
    root: &Path,
    run_id: &str,
    create: bool,
) -> Result<(PathBuf, PathBuf), DurableRunError> {
    validate_run_id(run_id)?;
    if create {
        std::fs::create_dir_all(root).map_err(|_| {
            DurableRunError::SandboxStateRefused("sandbox root not creatable".into())
        })?;
    }
    let canonical_root = std::fs::canonicalize(root)
        .map_err(|_| DurableRunError::SandboxStateRefused("sandbox root not canonical".into()))?;
    let run_root = canonical_root.join(run_id);
    // A broken symlink (or any non-directory entry) at the run path is a
    // fail-closed identity refusal — never a mkdir target.
    if run_root.symlink_metadata().is_ok() && !run_root.is_dir() {
        return Err(DurableRunError::RunIdentityRejected(format!(
            "run sandbox {run_id:?} does not resolve to a directory inside the approved root"
        )));
    }
    if create && !run_root.exists() {
        std::fs::create_dir_all(&run_root).map_err(|_| {
            DurableRunError::SandboxStateRefused("sandbox root not creatable".into())
        })?;
    }
    let canonical = std::fs::canonicalize(&run_root)
        .map_err(|_| DurableRunError::SandboxStateRefused("sandbox root missing".into()))?;
    if canonical.parent() != Some(canonical_root.as_path()) {
        return Err(DurableRunError::RunIdentityRejected(format!(
            "run sandbox {run_id:?} resolves outside the approved root (symlink escape refused)"
        )));
    }
    Ok((canonical_root, canonical))
}

fn has_generations(canonical: &Path) -> bool {
    let generations = canonical.join("generations");
    let Ok(entries) = std::fs::read_dir(&generations) else {
        // No generations directory at all: nothing was ever published here.
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with("gen-") && name.ends_with(".snap")
    })
}

fn has_genesis_proof(canonical: &Path) -> bool {
    let generations = canonical.join("generations");
    let Ok(entries) = std::fs::read_dir(&generations) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy() == "gen-1.snap")
}

fn try_writer_record(run_id: &str, label: &str) -> Result<WriterLockRecord, DurableRunError> {
    WriterLockRecord::new(
        &format!("r29-{label}"),
        DURABLE_SUPERVISOR,
        &store_identity_for(run_id),
        DURABLE_OWNER_IDENTITY,
        &format!("r29-{label}-start"),
        LocalWriterEpoch::from_u64(DURABLE_INITIAL_EPOCH),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .map_err(|error| DurableRunError::WriterGuardUnavailable(format!("writer_record_{error:?}")))
}

fn try_reader_record(run_id: &str, scope: &str) -> Result<ReaderLockRecord, DurableRunError> {
    ReaderLockRecord::new(
        &store_identity_for(run_id),
        DURABLE_OWNER_IDENTITY,
        &format!("r29-{run_id}-{scope}"),
        scope,
        std::process::id(),
    )
    .map_err(|error| DurableRunError::Backend(format!("reader_record_{error:?}")))
}

fn bootstrap_observation(
    canonical: &Path,
    run_id: &str,
) -> Result<af_audit_runtime::durable::ProtectedBootstrapObservation, DurableRunError> {
    let mut session = VerifiedLocalBootstrapSession::open(
        canonical,
        try_reader_record(run_id, "r29-bootstrap")?,
        BootstrapLockMode::CooperativeExisting,
    )
    .map_err(|error| DurableRunError::Backend(error.code().to_owned()))?;
    session
        .bootstrap_current()
        .map_err(|error| DurableRunError::Backend(error.code().to_owned()))
}

/// The non-protected record type of every Round29 fact row. Deliberately
/// outside [`af_audit_runtime::stream::PROTECTED_RECORD_CATEGORIES`]: facts
/// ride the general stream append so the payload stays cumulative without
/// consuming permits (see `append_fact`).
pub const FACT_RECORD_TYPE: &str = "RUN_FACT_DURABLE";

/// Parses and digest-verifies recovered fact rows out of the protected
/// stream. Foreign narrative rows and any digest mismatch fail the recovery
/// (fail closed, never skipped).
fn recovered_facts(state: &ProtectedAppendState) -> Result<Vec<RecoveredFact>, DurableRunError> {
    let mut facts = Vec::new();
    for record in state.stream().records() {
        let kind = record.core.narrative_category.clone();
        let is_r29 = kind == FACT_KIND_RUN_BINDING
            || kind == FACT_KIND_TURN_COMMIT
            || kind == FACT_KIND_CHECKPOINT_BINDING
            || kind.starts_with(FACT_KIND_RESOURCE_PREFIX)
            || kind.starts_with(FACT_KIND_EFFECT_PREFIX);
        let is_r30 = kind == FACT_KIND_STORE_FORMAT
            || kind == FACT_KIND_TURN_FULL
            || kind == FACT_KIND_CHECKPOINT_V2
            || kind == FACT_KIND_EFFECT_RUNTIME_DISPATCH
            || kind == FACT_KIND_EFFECT_RUNTIME_RECEIPT;
        let is_r31 = kind == FACT_KIND_R31_FORMAT
            || kind == FACT_KIND_R31_HISTORY
            || kind == FACT_KIND_R31_TURN
            || kind == FACT_KIND_R31_CHECKPOINT
            || kind == FACT_KIND_R31_EFFECT_DISPATCH
            || kind == FACT_KIND_R31_EFFECT_RECEIPT;
        let is_r32 = kind.starts_with("r32.");
        if !is_r29 && !is_r30 && !is_r31 && !is_r32 {
            return Err(DurableRunError::FactContinuity(format!(
                "stream seq {} carries foreign narrative {kind:?}",
                record.envelope.seq.raw()
            )));
        }
        let Some(reference) = record.core.primary_evidence_refs.first() else {
            return Err(DurableRunError::FactContinuity(format!(
                "stream seq {} carries no evidence reference",
                record.envelope.seq.raw()
            )));
        };
        let material = reference.identity_reference.clone();
        if fact_digest(&material) != reference.evidence_digest.as_hex() {
            return Err(DurableRunError::FactContinuity(format!(
                "stream seq {} evidence digest does not recompute",
                record.envelope.seq.raw()
            )));
        }
        facts.push(RecoveredFact {
            stream_seq: record.envelope.seq.raw(),
            fact_kind: kind,
            identity: record.core.idempotency_key.clone(),
            material,
            record_digest_hex: record.digest.as_hex().to_string(),
        });
    }
    Ok(facts)
}

/// Extracts the sealed [`DurableRunBinding`] from either an R31
/// `r31.run_history` fact or a legacy R29/R30 `r29.run_binding` fact.
fn extract_binding_from_facts(
    facts: &[RecoveredFact],
) -> Result<DurableRunBinding, DurableRunError> {
    if let Some(history_fact) = facts
        .iter()
        .find(|fact| fact.fact_kind == FACT_KIND_R31_HISTORY)
    {
        return parse_r31_history(&history_fact.material).map(|h| h.binding);
    }
    let binding_fact = facts
        .iter()
        .find(|fact| fact.fact_kind == FACT_KIND_RUN_BINDING)
        .ok_or_else(|| DurableRunError::BindingMismatch("no run binding fact recorded".into()))?;
    parse_binding_material(&binding_fact.material).ok_or_else(|| {
        DurableRunError::BindingMismatch(
            "the recorded binding fact does not parse back into a binding".into(),
        )
    })
}

/// Resource entry counts by kind derived from recovered facts.
fn resource_counts(facts: &[RecoveredFact]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for fact in facts {
        if let Some(kind) = fact.fact_kind.strip_prefix(FACT_KIND_RESOURCE_PREFIX) {
            *counts.entry(kind.to_owned()).or_insert(0) += 1;
        }
    }
    counts
}

/// Result of the strict fact-stream audit every open performs. It derives
/// cursors by **sequential verification** of every turn fact — never by a
/// `max()` shortcut over ordinals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactStreamAudit {
    /// Whether the store carries an authoritative format fact (R30 or R31).
    pub authoritative: bool,
    /// Whether the store carries the Round31 reversible recoverable format.
    pub recoverable_semantic_replay: bool,
    /// Store format token (`AUTHORITATIVE_R31_RECOVERABLE` / `AUTHORITATIVE_R30` / `REFERENCE_ONLY`).
    pub format: String,
    /// Format version carried by the format fact, when authoritative.
    pub format_version: Option<u64>,
    /// Whether a run binding / history fact is present and well-formed.
    pub binding_present: bool,
    /// Highest verified contiguous turn ordinal (0 when none).
    pub mirrored_turns: u64,
    /// Journal cursor verified through the sequential turn walk.
    pub journal_cursor: u64,
    /// Number of turn facts verified.
    pub turn_count: usize,
    /// Number of checkpoint bindings/snapshots verified.
    pub checkpoint_count: usize,
}

/// Strictly verifies the recovered fact stream of one run store. Rules:
///
/// * every fact's content digest was already recomputed during recovery;
///   this pass verifies structure and **relations**;
/// * an authoritative (R30 or R31) store carries its format fact first,
///   exactly once, binding this store identity;
/// * turn facts are contiguous `1..=N` in stream order — a gap, a repeat or
///   an out-of-order ordinal is a fail-closed continuity violation (a
///   `max(turn)` shortcut can never pass here);
/// * each turn's envelopes continue the journal cursor exactly: envelope
///   seqs are contiguous from the previous cursor + 1, a no-envelope
///   (scheduling) turn keeps the cursor, and the processed seq equals the
///   last envelope seq (or the kept cursor);
/// * every envelope's payload digest recomputes from the carried payload
///   material (and for R31, every payload, decision, command id, command
///   payload digest, and embedded checkpoint closure is decoded and verified);
/// * checkpoint bindings/snapshots anchor against the **complete verified
///   turn history** (not just the latest cursor) and verify journal anchors;
/// * R31 runtime effect facts must bind a previously committed Outbox command;
/// * illegal content is refused, never skipped.
///
/// # Errors
/// [`DurableRunError::FactContinuity`] / [`DurableRunError::CodecRejected`]
/// on any violation.
#[allow(clippy::too_many_lines)]
pub fn verify_recovered_facts(
    run_id: &str,
    facts: &[RecoveredFact],
) -> Result<FactStreamAudit, DurableRunError> {
    let mut audit = FactStreamAudit {
        authoritative: false,
        recoverable_semantic_replay: false,
        format: DURABLE_FORMAT_REFERENCE_ONLY.to_owned(),
        format_version: None,
        binding_present: false,
        mirrored_turns: 0,
        journal_cursor: 0,
        turn_count: 0,
        checkpoint_count: 0,
    };
    let mut index = 0usize;
    // 1. Format fact: when present it must be the first fact.
    if let Some(first) = facts.first() {
        if first.fact_kind == FACT_KIND_R31_FORMAT {
            let parsed = parse_r31_store_format(&first.material).ok_or_else(|| {
                DurableRunError::FactContinuity("r31 store format fact does not parse".into())
            })?;
            if parsed.version != DURABLE_FORMAT_R31_VERSION {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 store format version {} is unsupported",
                    parsed.version
                )));
            }
            if parsed.store_identity != store_identity_for(run_id) {
                return Err(DurableRunError::FactContinuity(
                    "r31 store format fact binds a different store identity".into(),
                ));
            }
            if parsed.codec_version != crate::durable_codec::R31_CODEC_VERSION {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 store format carries unsupported codec {:?}",
                    parsed.codec_version
                )));
            }
            if parsed.grant_id != DURABLE_GRANT_R31_ID {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 store format carries unauthorized grant {:?}",
                    parsed.grant_id
                )));
            }
            if first.identity != DurableStoreFormatR31::identity(run_id) {
                return Err(DurableRunError::FactContinuity(
                    "r31 store format fact identity does not match run".into(),
                ));
            }
            audit.authoritative = true;
            audit.recoverable_semantic_replay = true;
            DURABLE_FORMAT_R31.clone_into(&mut audit.format);
            audit.format_version = Some(parsed.version);
            index = 1;
        } else if first.fact_kind == FACT_KIND_STORE_FORMAT {
            let (marker, fields) = parse_framed_material(&first.material).ok_or_else(|| {
                DurableRunError::FactContinuity("store format fact does not parse".into())
            })?;
            if marker != "r30format" || fields.len() != 2 {
                return Err(DurableRunError::FactContinuity(
                    "store format fact has an unknown layout".into(),
                ));
            }
            let version: u64 = fields[0].parse().map_err(|_| {
                DurableRunError::FactContinuity("store format version is not a number".into())
            })?;
            if version != DURABLE_FORMAT_VERSION {
                return Err(DurableRunError::FactContinuity(format!(
                    "store format version {version} is not the verified format"
                )));
            }
            if fields[1] != store_identity_for(run_id) {
                return Err(DurableRunError::FactContinuity(
                    "store format fact binds a different store identity".into(),
                ));
            }
            audit.authoritative = true;
            DURABLE_FORMAT_AUTHORITATIVE.clone_into(&mut audit.format);
            audit.format_version = Some(version);
            index = 1;
        }
    }
    // 2. Sequential walk over the remaining facts.
    let mut next_turn = 1u64;
    let mut last_state_version = 0u64;
    let mut seen_binding = false;
    let mut seen_format_dup = false;
    // Complete verified turn history: (turn_no, processed_seq, projection_digest_hex).
    let mut verified_turns: Vec<(u64, u64, String)> = Vec::new();
    // All decoded R31 journal envelopes by seq for exact checkpoint anchor verification.
    let mut verified_envelopes: BTreeMap<u64, af_durability::JournalEventEnvelope> =
        BTreeMap::new();
    // All committed R31 outbox command ids for effect authority binding.
    let mut committed_command_ids: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for fact in &facts[index..] {
        match fact.fact_kind.as_str() {
            FACT_KIND_STORE_FORMAT | FACT_KIND_R31_FORMAT => {
                seen_format_dup = true;
            }
            FACT_KIND_R31_HISTORY => {
                if !audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "r31.run_history requires r31.store_format v2".into(),
                    ));
                }
                if seen_binding {
                    return Err(DurableRunError::FactContinuity(
                        "duplicate run history/binding fact".into(),
                    ));
                }
                let parsed = parse_r31_history(&fact.material)?;
                if parsed.binding.run_id != run_id {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31.run_history binds run {:?}, not {run_id:?}",
                        parsed.binding.run_id
                    )));
                }
                if fact.identity != parsed.identity() {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31.run_history identity {} does not match run {run_id:?}",
                        fact.identity
                    )));
                }
                // Verify the document JSON parses cleanly as a WorkflowDocument.
                crate::document::WorkflowDocument::parse(&parsed.document_json).map_err(|e| {
                    DurableRunError::FactContinuity(format!(
                        "r31.run_history carries invalid workflow document: {e}"
                    ))
                })?;
                seen_binding = true;
                audit.binding_present = true;
            }
            FACT_KIND_RUN_BINDING => {
                if audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "legacy r29.run_binding inside an r31 store".into(),
                    ));
                }
                if seen_binding {
                    return Err(DurableRunError::FactContinuity(
                        "duplicate run binding fact".into(),
                    ));
                }
                let parsed = parse_binding_material(&fact.material).ok_or_else(|| {
                    DurableRunError::FactContinuity("run binding fact does not parse".into())
                })?;
                if parsed.run_id != run_id {
                    return Err(DurableRunError::FactContinuity(format!(
                        "run binding fact binds run {:?}, not {run_id:?}",
                        parsed.run_id
                    )));
                }
                seen_binding = true;
                audit.binding_present = true;
            }
            FACT_KIND_R31_TURN => {
                if !audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "r31.turn in a store without r31.store_format v2".into(),
                    ));
                }
                if !seen_binding {
                    return Err(DurableRunError::FactContinuity(
                        "r31.turn appeared before r31.run_history".into(),
                    ));
                }
                let turn = parse_r31_turn(&fact.material)?;
                if turn.run_id != run_id {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31.turn binds run {:?}, not {run_id:?}",
                        turn.run_id
                    )));
                }
                if fact.identity != turn.identity() {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31.turn identity {} does not match material (turn {})",
                        fact.identity, turn.turn_no
                    )));
                }
                if turn.turn_no != next_turn {
                    return Err(DurableRunError::FactContinuity(format!(
                        "expected r31 turn {next_turn} next in stream order, got {}",
                        turn.turn_no
                    )));
                }
                if turn.state_version <= last_state_version {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31 turn {} state_version {} did not advance past {last_state_version}",
                        turn.turn_no, turn.state_version
                    )));
                }
                verify_r31_turn_relations(&turn, audit.journal_cursor)?;
                for env in &turn.envelopes {
                    verified_envelopes.insert(env.journal_seq, env.clone());
                }
                for cmd in &turn.commands {
                    committed_command_ids.insert(cmd.command_id.hex());
                }
                verified_turns.push((
                    turn.turn_no,
                    turn.processed_seq,
                    turn.projection_digest_hex.clone(),
                ));
                if let Some(encoded_cp) = &turn.checkpoint_encoded {
                    let decoded = crate::durable_codec::decode_checkpoint_snapshot(encoded_cp)
                        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
                    verify_r31_checkpoint_against_history(
                        run_id,
                        &decoded,
                        &verified_turns,
                        &verified_envelopes,
                    )?;
                    if decoded.turn_no != turn.turn_no {
                        return Err(DurableRunError::FactContinuity(format!(
                            "embedded checkpoint turn {} disagrees with enclosing turn {}",
                            decoded.turn_no, turn.turn_no
                        )));
                    }
                    audit.checkpoint_count += 1;
                }
                next_turn += 1;
                last_state_version = turn.state_version;
                audit.mirrored_turns = turn.turn_no;
                audit.journal_cursor = turn.processed_seq;
                audit.turn_count += 1;
            }
            FACT_KIND_R31_CHECKPOINT => {
                if !audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "r31.checkpoint in a store without r31.store_format v2".into(),
                    ));
                }
                let cp_fact = parse_r31_checkpoint(&fact.material)?;
                if cp_fact.run_id != run_id {
                    return Err(DurableRunError::FactContinuity(
                        "r31.checkpoint binds a different run".into(),
                    ));
                }
                if fact.identity != cp_fact.identity() {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31.checkpoint identity {} does not match material",
                        fact.identity
                    )));
                }
                let decoded =
                    crate::durable_codec::decode_checkpoint_snapshot(&cp_fact.encoded_snapshot)
                        .map_err(|e| DurableRunError::CodecRejected(e.to_string()))?;
                if decoded.turn_no != cp_fact.turn_no
                    || decoded.snapshot.processed_journal_seq != cp_fact.journal_cursor
                {
                    return Err(DurableRunError::FactContinuity(
                        "r31.checkpoint header turn/cursor disagrees with encoded snapshot".into(),
                    ));
                }
                verify_r31_checkpoint_against_history(
                    run_id,
                    &decoded,
                    &verified_turns,
                    &verified_envelopes,
                )?;
                audit.checkpoint_count += 1;
            }
            FACT_KIND_R31_EFFECT_DISPATCH | FACT_KIND_R31_EFFECT_RECEIPT => {
                if !audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "r31 effect fact in a store without r31.store_format v2".into(),
                    ));
                }
                let eff = parse_r31_effect(&fact.material)?;
                if eff.run_id != run_id {
                    return Err(DurableRunError::FactContinuity(
                        "r31 effect fact binds a different run".into(),
                    ));
                }
                if eff.fact_kind() != fact.fact_kind || fact.identity != eff.identity() {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31 effect fact identity/kind mismatch for {}",
                        fact.identity
                    )));
                }
                if eff.command_id_hex.is_empty()
                    || !committed_command_ids.contains(&eff.command_id_hex)
                {
                    return Err(DurableRunError::FactContinuity(format!(
                        "r31 effect fact {} references uncommitted outbox command {:?}",
                        fact.identity, eff.command_id_hex
                    )));
                }
            }
            FACT_KIND_TURN_FULL => {
                if audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "r30.turn inside an r31 store".into(),
                    ));
                }
                let turn = parse_full_turn_fact(&fact.material).ok_or_else(|| {
                    DurableRunError::FactContinuity(format!(
                        "turn fact {} does not parse",
                        fact.identity
                    ))
                })?;
                if !audit.authoritative {
                    return Err(DurableRunError::FactContinuity(
                        "full turn fact in a store without a format fact".into(),
                    ));
                }
                if fact.identity != turn.identity(run_id) {
                    return Err(DurableRunError::FactContinuity(format!(
                        "turn fact identity {} does not match its material (turn {})",
                        fact.identity, turn.turn_no
                    )));
                }
                if turn.turn_no != next_turn {
                    return Err(DurableRunError::FactContinuity(format!(
                        "expected turn {next_turn} next in stream order, got {} (continuity is verified sequentially, not by max())",
                        turn.turn_no
                    )));
                }
                next_turn += 1;
                verify_full_turn_relations(&turn, audit.journal_cursor)?;
                audit.mirrored_turns = turn.turn_no;
                audit.journal_cursor = turn.processed_seq;
                audit.turn_count += 1;
                verified_turns.push((
                    turn.turn_no,
                    turn.processed_seq,
                    turn.projection_digest_hex.clone(),
                ));
            }
            FACT_KIND_TURN_COMMIT => {
                if audit.authoritative {
                    return Err(DurableRunError::FactContinuity(
                        "legacy turn fact inside an authoritative store".into(),
                    ));
                }
                let parts = fact.material.split('|').collect::<Vec<_>>();
                if parts.len() != 8 || parts[0] != "turn" {
                    return Err(DurableRunError::FactContinuity(format!(
                        "legacy turn fact {} has a malformed summary",
                        fact.identity
                    )));
                }
                let turn_no: u64 = parts[1].parse().map_err(|_| {
                    DurableRunError::FactContinuity("legacy turn ordinal is not a number".into())
                })?;
                if turn_no != next_turn {
                    return Err(DurableRunError::FactContinuity(format!(
                        "expected legacy turn {next_turn} next, got {turn_no}"
                    )));
                }
                next_turn += 1;
                let processed: u64 = parts[5].parse().map_err(|_| {
                    DurableRunError::FactContinuity("legacy processed seq is not a number".into())
                })?;
                if processed < audit.journal_cursor {
                    return Err(DurableRunError::FactContinuity(format!(
                        "legacy turn {turn_no} moves the cursor backwards"
                    )));
                }
                audit.mirrored_turns = turn_no;
                audit.journal_cursor = processed;
                audit.turn_count += 1;
                verified_turns.push((turn_no, processed, parts[7].to_owned()));
            }
            FACT_KIND_CHECKPOINT_BINDING | FACT_KIND_CHECKPOINT_V2 => {
                if audit.recoverable_semantic_replay {
                    return Err(DurableRunError::FactContinuity(
                        "legacy r29/r30 checkpoint inside an r31 store".into(),
                    ));
                }
                if fact.fact_kind == FACT_KIND_CHECKPOINT_V2 && !audit.authoritative {
                    return Err(DurableRunError::FactContinuity(
                        "v2 checkpoint fact in a store without a format fact".into(),
                    ));
                }
                if fact.fact_kind == FACT_KIND_CHECKPOINT_BINDING && audit.authoritative {
                    return Err(DurableRunError::FactContinuity(
                        "legacy checkpoint fact inside an authoritative store".into(),
                    ));
                }
                let (turn_opt, cursor, projection_hex) =
                    if fact.fact_kind == FACT_KIND_CHECKPOINT_V2 {
                        let parsed = parse_checkpoint_v2(&fact.material).ok_or_else(|| {
                            DurableRunError::FactContinuity(format!(
                                "checkpoint fact {} does not parse",
                                fact.identity
                            ))
                        })?;
                        if parsed.run_id != run_id {
                            return Err(DurableRunError::FactContinuity(
                                "checkpoint fact binds a different run".into(),
                            ));
                        }
                        let expected_identity = DurableCheckpointBindingV2 {
                            journal_cursor: parsed.journal_cursor,
                            ..parsed.clone()
                        }
                        .identity();
                        if fact.identity != expected_identity {
                            return Err(DurableRunError::FactContinuity(format!(
                                "checkpoint fact identity {} does not match its material",
                                fact.identity
                            )));
                        }
                        (
                            Some(parsed.turn_no),
                            parsed.journal_cursor,
                            parsed.state_projection_digest_hex,
                        )
                    } else {
                        let parts = fact.material.split('|').collect::<Vec<_>>();
                        if parts.len() != 7 || parts[0] != "checkpoint" {
                            return Err(DurableRunError::FactContinuity(format!(
                                "legacy checkpoint fact {} is malformed",
                                fact.identity
                            )));
                        }
                        let cursor: u64 = parts[1].parse().map_err(|_| {
                            DurableRunError::FactContinuity(
                                "legacy checkpoint cursor is not a number".into(),
                            )
                        })?;
                        (None, cursor, parts[6].to_owned())
                    };
                if cursor > audit.journal_cursor {
                    return Err(DurableRunError::FactContinuity(format!(
                        "checkpoint cursor {cursor} is past the verified journal cursor {}",
                        audit.journal_cursor
                    )));
                }
                if cursor > 0 {
                    let matched = verified_turns.iter().any(|(t, c, proj)| {
                        *c == cursor
                            && turn_opt.is_none_or(|want| want == 0 || *t == want)
                            && *proj == projection_hex
                    });
                    if !matched {
                        return Err(DurableRunError::FactContinuity(format!(
                            "checkpoint projection/turn does not match any verified turn at cursor {cursor}"
                        )));
                    }
                }
                audit.checkpoint_count += 1;
            }
            kind if kind.starts_with(FACT_KIND_RESOURCE_PREFIX) => {
                DurableResourceEntry::parsed(&fact.material).ok_or_else(|| {
                    DurableRunError::FactContinuity(format!(
                        "resource fact {} has malformed material",
                        fact.identity
                    ))
                })?;
            }
            FACT_KIND_EFFECT_RUNTIME_DISPATCH | FACT_KIND_EFFECT_RUNTIME_RECEIPT => {
                if !audit.authoritative {
                    return Err(DurableRunError::FactContinuity(
                        "runtime effect fact in a store without a format fact".into(),
                    ));
                }
                let (marker, fields) = parse_framed_material(&fact.material).ok_or_else(|| {
                    DurableRunError::FactContinuity(format!(
                        "runtime effect fact {} does not parse",
                        fact.identity
                    ))
                })?;
                if marker != "r30effect" || fields.len() != 14 {
                    return Err(DurableRunError::FactContinuity(format!(
                        "runtime effect fact {} has an unknown layout",
                        fact.identity
                    )));
                }
            }
            kind if kind.starts_with(FACT_KIND_EFFECT_PREFIX) => {
                if !kind.starts_with("r29.effect_dispatch")
                    && !kind.starts_with("r29.effect_receipt")
                {
                    return Err(DurableRunError::FactContinuity(format!(
                        "unknown effect fact kind {kind:?}"
                    )));
                }
            }
            kind if kind.starts_with("r32.") => {
                // Parsed and relation-verified as one complete R32 candidate
                // below; no independent post-hoc R32 mirror is accepted.
            }
            other => {
                return Err(DurableRunError::FactContinuity(format!(
                    "stream carries an unverified fact kind {other:?}"
                )));
            }
        }
    }
    if seen_format_dup {
        return Err(DurableRunError::FactContinuity(
            "duplicate store format fact".into(),
        ));
    }
    if audit.authoritative && !audit.binding_present && audit.turn_count > 0 {
        return Err(DurableRunError::FactContinuity(
            "authoritative store carries turns without a run binding/history fact".into(),
        ));
    }
    let _ = crate::durable_takeover::verify_r32_facts(run_id, facts)?;
    Ok(audit)
}

fn verify_r31_turn_relations(
    turn: &DurableTurnFactR31,
    journal_cursor: u64,
) -> Result<(), DurableRunError> {
    for (offset, envelope) in turn.envelopes.iter().enumerate() {
        let expected_seq = journal_cursor + 1 + u64::try_from(offset).unwrap_or(u64::MAX);
        if envelope.journal_seq != expected_seq {
            return Err(DurableRunError::FactContinuity(format!(
                "r31 turn {} envelope seq {} breaks continuity (expected {expected_seq})",
                turn.turn_no, envelope.journal_seq
            )));
        }
        if expected_seq == 1 && envelope.event_type != "RunStarted" {
            return Err(DurableRunError::FactContinuity(
                "r31 journal seq 1 must be RunStarted".into(),
            ));
        }
    }
    let last_envelope_seq = turn
        .envelopes
        .last()
        .map_or(journal_cursor, |envelope| envelope.journal_seq);
    if turn.processed_seq != last_envelope_seq {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 turn {} processed_seq {} != last envelope seq {last_envelope_seq}",
            turn.turn_no, turn.processed_seq
        )));
    }
    match turn.external_seq {
        Some(external) => {
            let Some(first) = turn.envelopes.first() else {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 turn {} names external_seq {external} with no envelopes",
                    turn.turn_no
                )));
            };
            if first.journal_seq != external {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 turn {} external_seq {external} != first envelope seq {}",
                    turn.turn_no, first.journal_seq
                )));
            }
            if first.payload.is_internal_decision() {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 turn {} external_seq {external} cannot carry an internal decision",
                    turn.turn_no
                )));
            }
        }
        None => {
            if !turn.decisions.is_empty() || !turn.envelopes.is_empty() {
                return Err(DurableRunError::FactContinuity(format!(
                    "r31 no-event scheduling turn {} cannot carry decisions or envelopes",
                    turn.turn_no
                )));
            }
        }
    }
    let expected_decision_count = turn
        .envelopes
        .len()
        .saturating_sub(usize::from(turn.external_seq.is_some()));
    if turn.decisions.len() != expected_decision_count {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 turn {} decision count {} != envelope decision count {expected_decision_count}",
            turn.turn_no,
            turn.decisions.len()
        )));
    }
    for (seq, key) in &turn.decisions {
        let Some(env) = turn.envelopes.iter().find(|e| e.journal_seq == *seq) else {
            return Err(DurableRunError::FactContinuity(format!(
                "r31 turn {} decision seq {seq} missing from envelopes",
                turn.turn_no
            )));
        };
        if env.event_key != *key {
            return Err(DurableRunError::FactContinuity(format!(
                "r31 turn {} decision key {key:?} != envelope key {:?}",
                turn.turn_no, env.event_key
            )));
        }
        if !env.payload.is_internal_decision() {
            return Err(DurableRunError::FactContinuity(format!(
                "r31 turn {} decision seq {seq} carries non-decision payload {:?}",
                turn.turn_no, env.event_type
            )));
        }
    }
    Ok(())
}

fn verify_r31_checkpoint_against_history(
    run_id: &str,
    decoded: &crate::durable_codec::DecodedCheckpointRecord,
    verified_turns: &[(u64, u64, String)],
    verified_envelopes: &BTreeMap<u64, af_durability::JournalEventEnvelope>,
) -> Result<(), DurableRunError> {
    if decoded.snapshot.run_id != run_id {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 checkpoint binds run {:?}, not {run_id:?}",
            decoded.snapshot.run_id
        )));
    }
    if decoded.reducer_revision != af_reference_interpreter::REDUCER_CLOSURE_REVISION {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 checkpoint reducer revision {:?} does not match pinned revision",
            decoded.reducer_revision
        )));
    }
    let proj_hex = hex_bytes(&decoded.snapshot.state_projection_digest);
    let exact_turn_match = verified_turns.iter().any(|(t, c, p)| {
        *t == decoded.turn_no && *c == decoded.snapshot.processed_journal_seq && *p == proj_hex
    });
    if !exact_turn_match {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 checkpoint (turn {}, cursor {}) does not match any verified turn projection in full history",
            decoded.turn_no, decoded.snapshot.processed_journal_seq
        )));
    }
    // Verify journal anchor against the actual decoded journal envelope at cursor.
    let anchor = decoded.snapshot.journal_anchor;
    if anchor.journal_seq != decoded.snapshot.processed_journal_seq {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 checkpoint anchor seq {} != processed_journal_seq {}",
            anchor.journal_seq, decoded.snapshot.processed_journal_seq
        )));
    }
    let expected_anchor = if anchor.journal_seq == 0 {
        af_durability::journal::internal_sha2(b"anchor/empty")
    } else {
        let env = verified_envelopes.get(&anchor.journal_seq).ok_or_else(|| {
            DurableRunError::FactContinuity(format!(
                "r31 checkpoint anchor seq {} missing from verified journal envelopes",
                anchor.journal_seq
            ))
        })?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"anchor");
        bytes.extend_from_slice(&env.integrity_digest());
        af_durability::journal::internal_sha2(&bytes)
    };
    if anchor.anchor_digest != expected_anchor {
        return Err(DurableRunError::FactContinuity(format!(
            "r31 checkpoint journal anchor digest mismatch at seq {}",
            anchor.journal_seq
        )));
    }
    Ok(())
}

/// Verifies the committed-turn relations of one full fact against the
/// verified cursor: envelope seq continuity, processed-seq placement and
/// payload-digest recomputation from the carried material.
fn verify_full_turn_relations(
    turn: &DurableFullTurnFact,
    journal_cursor: u64,
) -> Result<(), DurableRunError> {
    // Envelopes must continue the cursor exactly.
    for (offset, envelope) in turn.envelopes.iter().enumerate() {
        let expected_seq = journal_cursor + 1 + u64::try_from(offset).unwrap_or(u64::MAX);
        if envelope.journal_seq != expected_seq {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {} envelope seq {} breaks continuity (expected {expected_seq})",
                turn.turn_no, envelope.journal_seq
            )));
        }
        // The payload digest must recompute from the carried material —
        // the digest is *verified*, never merely compared against a claim.
        let recomputed = hex_bytes(&af_durability::journal::internal_sha2(
            envelope.payload_material.as_bytes(),
        ));
        if recomputed != envelope.payload_digest_hex {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {} envelope {} payload digest does not recompute from its material",
                turn.turn_no, envelope.journal_seq
            )));
        }
    }
    let last_envelope_seq = turn
        .envelopes
        .last()
        .map_or(journal_cursor, |envelope| envelope.journal_seq);
    if turn.processed_seq != last_envelope_seq {
        return Err(DurableRunError::FactContinuity(format!(
            "turn {} processed seq {} does not match its last envelope seq {last_envelope_seq}",
            turn.turn_no, turn.processed_seq
        )));
    }
    // External fact must be the first envelope when present.
    if let Some(external) = turn.external_seq
        && turn
            .envelopes
            .first()
            .is_none_or(|first| first.journal_seq != external)
    {
        return Err(DurableRunError::FactContinuity(format!(
            "turn {} names external seq {external} but its first envelope is not that fact",
            turn.turn_no
        )));
    }
    // Decision seqs must be part of the turn's envelopes.
    for (seq, _key) in &turn.decisions {
        if !turn
            .envelopes
            .iter()
            .any(|envelope| envelope.journal_seq == *seq)
        {
            return Err(DurableRunError::FactContinuity(format!(
                "turn {} decision seq {seq} is not among its envelopes",
                turn.turn_no
            )));
        }
    }
    Ok(())
}

/// Parses a full turn fact back out of its framed material.
#[must_use]
pub fn parse_full_turn_fact(material: &str) -> Option<DurableFullTurnFact> {
    let (marker, fields) = parse_framed_material(material)?;
    if marker != "r30turn" {
        return None;
    }
    let mut cursor = 0usize;
    let mut next = || -> Option<String> {
        let value = fields.get(cursor).cloned();
        cursor += 1;
        value
    };
    let turn_no: u64 = next()?.parse().ok()?;
    let epoch: u64 = next()?.parse().ok()?;
    let commit_digest_hex = next()?;
    let external_raw = next()?;
    let external_seq = match external_raw.as_str() {
        "none" => None,
        other => Some(other.parse().ok()?),
    };
    let processed_seq: u64 = next()?.parse().ok()?;
    let projection_digest_hex = next()?;
    let envelope_count: usize = next()?.parse().ok()?;
    let mut envelopes = Vec::with_capacity(envelope_count);
    for _ in 0..envelope_count {
        envelopes.push(DurableJournalEnvelopeMaterial {
            journal_seq: next()?.parse().ok()?,
            event_type: next()?,
            event_key: next()?,
            event_id: next()?,
            source: next()?,
            target: next()?,
            payload_digest_hex: next()?,
            payload_material: next()?,
            dedupe_digest_hex: next()?,
        });
    }
    let decision_count: usize = next()?.parse().ok()?;
    let mut decisions = Vec::with_capacity(decision_count);
    for _ in 0..decision_count {
        decisions.push((next()?.parse().ok()?, next()?));
    }
    let command_count: usize = next()?.parse().ok()?;
    let mut commands = Vec::with_capacity(command_count);
    for _ in 0..command_count {
        commands.push(DurableCommandMaterial {
            command_id_hex: next()?,
            slot: next()?,
            command_type: next()?,
            payload_digest_hex: next()?,
            state: next()?,
        });
    }
    if cursor != fields.len() {
        return None;
    }
    Some(DurableFullTurnFact {
        turn_no,
        epoch,
        commit_digest_hex,
        external_seq,
        processed_seq,
        projection_digest_hex,
        envelopes,
        decisions,
        commands,
    })
}

/// Parses a v2 checkpoint binding out of its framed material.
#[must_use]
pub fn parse_checkpoint_v2(material: &str) -> Option<DurableCheckpointBindingV2> {
    let (marker, fields) = parse_framed_material(material)?;
    if marker != "r30checkpoint" || fields.len() != 10 {
        return None;
    }
    Some(DurableCheckpointBindingV2 {
        run_id: fields[0].clone(),
        epoch: fields[1].parse().ok()?,
        turn_no: fields[2].parse().ok()?,
        journal_cursor: fields[3].parse().ok()?,
        journal_anchor_hex: fields[4].clone(),
        plan_ir_digest_hex: fields[5].clone(),
        reducer_revision: fields[6].clone(),
        semantics_version: fields[7].clone(),
        max_task_attempts: fields[8].parse().ok()?,
        state_projection_digest_hex: fields[9].clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn status_from_parts(
    root: &Path,
    binding: &DurableRunBinding,
    authority_verified: bool,
    generation: u64,
    state_revision: u64,
    fact_count: usize,
    indexed_transactions: usize,
    facts: &[RecoveredFact],
    ledger: &ResourceLedgerState,
    audit: &FactStreamAudit,
) -> DurableStoreStatus {
    let settled_units = ledger.settled.values().sum();
    let effect_count = facts
        .iter()
        .filter(|fact| {
            fact.fact_kind.starts_with(FACT_KIND_EFFECT_PREFIX)
                || fact.fact_kind == FACT_KIND_EFFECT_RUNTIME_DISPATCH
                || fact.fact_kind == FACT_KIND_EFFECT_RUNTIME_RECEIPT
                || fact.fact_kind == FACT_KIND_R31_EFFECT_DISPATCH
                || fact.fact_kind == FACT_KIND_R31_EFFECT_RECEIPT
        })
        .count();
    let checkpoint_bindings = audit.checkpoint_count;
    let binding_verified = facts.iter().any(|fact| {
        (fact.fact_kind == FACT_KIND_RUN_BINDING && fact.material == binding.canonical_material())
            || (fact.fact_kind == FACT_KIND_R31_HISTORY
                && parse_r31_history(&fact.material)
                    .is_ok_and(|h| h.binding.canonical_material() == binding.canonical_material()))
    });
    let (mirrored_turns, journal_cursor) = (audit.mirrored_turns, audit.journal_cursor);
    let mut blocks = vec![
        DurableBlockReason {
            code: "CROSS_PROCESS_EXECUTION_RESTORE".to_owned(),
            detail: "no fresh process resumes execution from this store".to_owned(),
        },
        DurableBlockReason {
            code: "LOCAL_PROTOTYPE_DURABILITY".to_owned(),
            detail: "observed local persistence only; not power-loss durability".to_owned(),
        },
    ];
    if !audit.authoritative {
        blocks.push(DurableBlockReason {
            code: "REFERENCE_ONLY_HISTORY".to_owned(),
            detail:
                "pre-Round30 store: summary evidence only; no payload material, not a recovery input"
                    .to_owned(),
        });
    } else if !audit.recoverable_semantic_replay {
        blocks.push(DurableBlockReason {
            code: "NON_REVERSIBLE_R30_HISTORY".to_owned(),
            detail: "Round30 store preserved untouched; lacks R31 reversible payload/history materials for cross-process semantic replay".to_owned(),
        });
    }
    let commit_authority = if audit.recoverable_semantic_replay {
        "PRE_PUBLICATION_DURABLE_R31"
    } else if audit.authoritative {
        "POST_TURN_MIRROR_R30"
    } else {
        "REFERENCE_ONLY_R29"
    };
    DurableStoreStatus {
        root: root.display().to_string(),
        store_identity: store_identity_for(&binding.run_id),
        owner_identity: DURABLE_OWNER_IDENTITY.to_string(),
        authority_verified,
        generation,
        state_revision,
        fact_count,
        indexed_transactions,
        mirrored_turns,
        journal_cursor,
        resource_counts: resource_counts(facts),
        settled_units,
        effect_count,
        checkpoint_bindings,
        binding_verified,
        format: audit.format.clone(),
        authoritative: audit.authoritative,
        recoverable_semantic_replay: audit.recoverable_semantic_replay,
        commit_authority: commit_authority.to_owned(),
        reference_only: !audit.authoritative,
        scope: DURABLE_STORE_SCOPE.to_string(),
        cross_process_execution_restore: CROSS_PROCESS_EXECUTION_RESTORE.to_string(),
        persistent_resource_ledger: PERSISTENT_RESOURCE_LEDGER.to_string(),
        blocks,
    }
}
