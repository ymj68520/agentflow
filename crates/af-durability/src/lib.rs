//! AgentFlow P5 durability model: Canonical Journal, Canonical Acceptance
//! Gate, atomic `AppendTurn`, Transactional Command Outbox, Checkpoint /
//! Recovery and Writer Fencing.
//!
//! # Status: INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED
//!
//! This crate is the Rust **internal transaction model** of the durability
//! layer (SPEC P5 §3.2): it verifies state transitions and transaction
//! boundaries as a single-process in-memory model with clone-and-swap commit
//! and failpoint crash injection. It does **not** implement a durable storage
//! backend (SPEC P5 §3.3 — no approved storage engine exists in this
//! repository; persistence is BLOCKED), so **cross-process durable recovery
//! is NOT verified** by this model.
//!
//! Explicit non-claims:
//!
//! * **No wire ABI.** No type here is a frozen machine definition. The
//!   `JournalEventEnvelope` / Outbox / Checkpoint field-level AFIDL modules
//!   are still missing (P4 report §12); nothing here registers or pretends
//!   to be one.
//! * **No new public digest domain.** `TurnId`, `TurnCommitDigest`,
//!   `StateDigest` and dedupe-digest byte derivations are not frozen; this
//!   model uses explicit internal restricted representations (plain SHA-256
//!   over internal encodings, marked `INTERNAL`), never
//!   [`af_core::DigestDomain`].
//! * **No production runtime claims.** The P4 reference interpreter is reused
//!   only for conformance, recovery semantic equivalence, transaction
//!   proposal verification and negative mismatch detection (SPEC P5 §11);
//!   it is not a production reducer and the turn-proposal injection interface
//!   is not a public write-anything API.
//! * **Command ACK is not a Journal fact.** The ACK type cannot be converted
//!   into a journal event and never advances workflow lifecycle.
//! * **Checkpoint is not a second truth.** Authority order is
//!   `RunManifest + EpochManifest + PlanCore + Canonical Journal + Normative
//!   Reducer > Checkpoint`; checkpoints are validated derived caches.
//! * **Journal is the only workflow semantic truth** in this model; the
//!   materialized state pointer is a committed derivative of it.
//!
//! Module map (v6 §22.5–§22.10, §24.5–§24.11, §24.18, §24.19):
//!
//! | module | content |
//! |---|---|
//! | [`fencing`] | five distinct generation kinds + ownership CAS + stale-owner rejection |
//! | [`journal`] | per-Run canonical journal, envelope, seq continuity, EventKey dedupe/conflict |
//! | [`candidate`] | external semantic candidate (cannot carry trusted fields) + durable pending ingress |
//! | [`gate`] | Canonical Acceptance Gate (`head - processed ∈ {0,1}`), derived not stored |
//! | [`outbox`] | transactional outbox, command/delivery identity, ACK boundary, handler model |
//! | [`projection`] | typed semantic state projection (internal, deterministic) |
//! | [`checkpoint`] | checkpoint snapshot, validation, K≤N selection, fallback |
//! | [`turn`] | AppendTurn proposal + commit digest (internal representation) |
//! | [`store`] | the transactional durability store: clone-and-swap commit, CAS, failpoints |
//! | [`recovery`] | full replay vs checkpoint+tail recovery and equivalence checking |

pub mod candidate;
pub mod checkpoint;
pub mod error;
pub mod fencing;
pub mod gate;
pub mod journal;
pub mod outbox;
pub mod projection;
pub mod proposal;
pub mod recovery;
pub mod store;
pub mod turn;

pub use candidate::{ExternalSemanticCandidate, PendingFactStore};
pub use checkpoint::{
    CheckpointRejection, CheckpointStateSnapshot, JournalAnchor, PlanPin, STATE_SCHEMA_IDENTITY,
};
pub use error::DurabilityError;
pub use fencing::{
    AttemptExecutionGeneration, CommandDispatchGeneration, ExecutionEpoch, JournalWriterFence,
    RunIdentity, RunOwnerGeneration, RunOwnershipRecord,
};
pub use gate::AcceptanceGate;
pub use journal::{AppendOutcome, DedupeInput, JournalEventEnvelope, JournalState, KeyBinding};
pub use outbox::{
    AckKind, CommandId, CommandSlotKey, Delivery, DeliveryId, DispatchOutcome, HandlerTargetState,
    OutboxEntry, OutboxEntryState, OutboxState, SimulatedHandler,
};
pub use projection::{InstanceProjection, SemanticStateProjection};
pub use proposal::{VerifiedProposal, build_verified_proposal};
pub use store::{
    AdmissionOutcome, Corruption, CrashRecord, DurabilityStore, Failpoint, StagedCommit,
    StagedPublication, StagedTurn, StagedTurnCommit, StoreState, VerifiedRecoveredStoreParts,
};
pub use turn::{CommittedTurn, TurnCommitDigest, TurnCommitOutcome, TurnKey, TurnProposal};
