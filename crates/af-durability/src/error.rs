//! Fail-closed error vocabulary of the durability model. Every error is a
//! hard stop: the model never falls back to last-write-wins, silent skips or
//! invented facts (v6 §24.5/§24.6/§24.19).

use crate::store::Failpoint;
use std::fmt;

/// One durability-model failure. All variants fail closed: the committed
/// durable state is unchanged by a rejected operation (crash points are the
/// exception — they are recorded, not silent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DurabilityError {
    /// The candidate / fact belongs to a different Run than the store.
    RunIdentityMismatch { expected: String, actual: String },
    /// The candidate / fact carries a foreign `ExecutionEpoch`.
    EpochMismatch { expected: u64, actual: u64 },
    /// A write arrived under an invalid or stale writer fence
    /// (`STALE_OWNER`, v6 §24.18): after ownership takeover there is no
    /// third split-brain outcome.
    StaleOwner,
    /// A post-`RunStarted` canonical write was attempted without a fence.
    FenceRequired,
    /// Linearization failure: the staged transaction was built on an older
    /// store version; a concurrent transaction already committed.
    StaleBase {
        base_version: u64,
        current_version: u64,
    },
    /// The Canonical Acceptance Gate is closed (`head != processed`), so a
    /// new external fact cannot be accepted right now (v6 §24.6).
    GateClosed { head: u64, processed: u64 },
    /// Same `EventKey` with an incompatible dedupe digest — must conflict,
    /// never last-write-wins (v6 §24.5).
    EventKeyConflict { key: String },
    /// The journal has not been initialized with `RunStarted` at seq 1.
    JournalNotInitialized,
    /// A journal envelope carries an event type outside the frozen 22-name
    /// family, or violates envelope integrity. Unknown journal content is
    /// fail closed during replay too — unlike an unknown checkpoint version,
    /// it is never skipped (v6 §24.19).
    UnknownJournalContent { detail: String },
    /// Journal seq continuity broken (durable corruption).
    JournalSeqViolation { detail: String },
    /// Same `TurnId` committed with a different `TurnCommitDigest` —
    /// determinism violation, rejected (v6 §24.6).
    TurnDeterminismViolation { turn: String },
    /// A structurally invalid turn proposal (wrong base, wrong processed
    /// seq, foreign vocabulary, gate arithmetic violation).
    TurnStructural(String),
    /// Same `CommandId` with a different payload —
    /// `RUNTIME_COMMAND_CONFLICT` (v6 §24.10).
    CommandConflict { detail: String },
    /// A command was not found in the committed outbox (commands can only be
    /// dispatched from committed outbox entries).
    CommandUnknown,
    /// A dispatcher presented a stale `CommandDispatchGeneration` after the
    /// dispatch watermark advanced (takeover of the outbox dispatcher).
    StaleDispatch { presented: u64, watermark: u64 },
    /// A terminal transport condition: the command will never be delivered
    /// again (no workflow retry budget is consumed by this either).
    TransportTerminal { command: String },
    /// A checkpoint cannot be created at a non-boundary point (unfinished
    /// turn / gate closed).
    CheckpointNotAtTurnBoundary { head: u64, processed: u64 },
    /// Recovery produced a different semantic state than canonical replay —
    /// fail closed, never trust either side (v6 §22.8).
    RecoveryMismatch(String),
    /// An armed failpoint fired: the modeled process crashed at that point.
    /// This is a *reported crash*, not a silent failure; committed durable
    /// state is exactly the pre-crash truth.
    Crashed(Failpoint),
    /// A journal has no explicit reducer-revision binding. Journal shape is
    /// not a version, so recovery refuses instead of reinterpreting it.
    HistoricalReducerRevisionUnbound,
}

impl fmt::Display for DurabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RunIdentityMismatch { expected, actual } => {
                write!(
                    f,
                    "run identity mismatch: store {expected:?}, fact {actual:?}"
                )
            }
            Self::EpochMismatch { expected, actual } => {
                write!(
                    f,
                    "execution epoch mismatch: store {expected}, fact {actual}"
                )
            }
            Self::StaleOwner => write!(f, "STALE_OWNER: writer fence no longer valid"),
            Self::FenceRequired => write!(f, "canonical write requires a valid writer fence"),
            Self::StaleBase {
                base_version,
                current_version,
            } => {
                write!(
                    f,
                    "stale base version {base_version} (current {current_version}): concurrent commit won"
                )
            }
            Self::GateClosed { head, processed } => {
                write!(
                    f,
                    "acceptance gate closed: head {head} != processed {processed}"
                )
            }
            Self::EventKeyConflict { key } => {
                write!(
                    f,
                    "EventKey conflict for {key:?}: same key, incompatible dedupe digest"
                )
            }
            Self::JournalNotInitialized => {
                write!(f, "journal not initialized: RunStarted must be seq 1")
            }
            Self::UnknownJournalContent { detail } => {
                write!(f, "unknown journal content (fail closed): {detail}")
            }
            Self::JournalSeqViolation { detail } => {
                write!(f, "journal seq continuity violation: {detail}")
            }
            Self::TurnDeterminismViolation { turn } => {
                write!(
                    f,
                    "determinism violation: TurnId {turn:?} committed with a different digest"
                )
            }
            Self::TurnStructural(detail) => write!(f, "invalid turn proposal: {detail}"),
            Self::CommandConflict { detail } => write!(f, "RUNTIME_COMMAND_CONFLICT: {detail}"),
            Self::CommandUnknown => write!(f, "command not in committed outbox"),
            Self::StaleDispatch {
                presented,
                watermark,
            } => {
                write!(
                    f,
                    "stale dispatch fence: presented {presented}, watermark {watermark}"
                )
            }
            Self::TransportTerminal { command } => {
                write!(f, "terminal transport condition for command {command}")
            }
            Self::CheckpointNotAtTurnBoundary { head, processed } => {
                write!(
                    f,
                    "checkpoint requires a committed turn boundary (head {head} != processed {processed})"
                )
            }
            Self::RecoveryMismatch(detail) => write!(f, "recovery mismatch: {detail}"),
            Self::Crashed(failpoint) => write!(f, "modeled crash at failpoint {failpoint:?}"),
            Self::HistoricalReducerRevisionUnbound => write!(
                f,
                "HISTORICAL_REDUCER_REVISION_UNBOUND: no plan/run/epoch reducer revision is bound; journal shape is not a version"
            ),
        }
    }
}

impl std::error::Error for DurabilityError {}
