//! P42 partial-genesis forward resolution (AF-PHASE-P42-EXECUTION@1 §9).
//!
//! P41 already supplied fail-closed *classification* of an interrupted
//! initialization: every partial state is distinguished from a genuinely fresh
//! namespace and never silently rebuilt. P42 adds the bounded *forward*
//! resolution vocabulary. Two capabilities are kept strictly separate:
//!
//! * fail-closed classification — identify that initialization is incomplete
//!   and refuse dangerous reinitialization (inherited from P41);
//! * safe forward resolution — when durable evidence already proves the
//!   genesis completed, confirm it idempotently without writing a byte,
//!   deleting a lock or minting a new identity.
//!
//! The only safe forward resume is the idempotent confirmation of a genesis
//! that is already fully durable (pointer + generation-1 proof + matching
//! request). A lock-only, candidate-only, orphan-generation, foreign-owner,
//! corrupted or unknown state returns a non-resumable verdict and fails closed:
//! resolution never removes a lock or generation, resets an owner marker,
//! clears an index or creates a new genesis identity to manufacture an
//! apparently clean empty store (GHV-033..040).

use super::GenesisError;
use super::admission::{OwnerMarkerObservation, inspect_materials};
use super::identity::GenesisRequest;
use super::lineage::{GenesisReceiptQuery, replay_genesis_lineage, verify_genesis_lineage};
use crate::ghv::GenesisHandoffViolation as GHV;

/// The eight bounded partial-genesis resolution outcomes (§9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisResolutionVerdict {
    /// The genesis is fully durable and already complete.
    GenesisAlreadyComplete,
    /// An identical request confirmed the existing genesis idempotently.
    GenesisReplayConfirmed,
    /// A candidate/lock exists but publication did not complete; recovery required.
    GenesisPreparedRecoveryRequired,
    /// Evidence supports a safe forward resume (only the durable-complete case).
    GenesisForwardResumeEligible,
    /// A forward resume completed through idempotent confirmation.
    GenesisForwardResumeCompleted,
    /// Two requests/identities conflict over one namespace.
    GenesisConflict,
    /// The history cannot be classified and needs explicit recovery.
    GenesisHistoryUnknown,
    /// Persisted genesis material failed integrity checks.
    GenesisCorrupted,
}

impl GenesisResolutionVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GenesisAlreadyComplete => "GENESIS_ALREADY_COMPLETE",
            Self::GenesisReplayConfirmed => "GENESIS_REPLAY_CONFIRMED",
            Self::GenesisPreparedRecoveryRequired => "GENESIS_PREPARED_RECOVERY_REQUIRED",
            Self::GenesisForwardResumeEligible => "GENESIS_FORWARD_RESUME_ELIGIBLE",
            Self::GenesisForwardResumeCompleted => "GENESIS_FORWARD_RESUME_COMPLETED",
            Self::GenesisConflict => "GENESIS_CONFLICT",
            Self::GenesisHistoryUnknown => "GENESIS_HISTORY_UNKNOWN",
            Self::GenesisCorrupted => "GENESIS_CORRUPTED",
        }
    }

    /// Whether this verdict permits any forward resolution at all. Only an
    /// already-durable genesis can be safely confirmed; every partial state is
    /// non-resumable and fails closed.
    #[must_use]
    pub const fn permits_forward_resume(self) -> bool {
        matches!(
            self,
            Self::GenesisAlreadyComplete
                | Self::GenesisForwardResumeEligible
                | Self::GenesisReplayConfirmed
                | Self::GenesisForwardResumeCompleted
        )
    }
}

/// The evidence-driven classification of one partial-genesis observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialGenesisResolution {
    /// The bounded resolution verdict.
    pub verdict: GenesisResolutionVerdict,
    /// P41 phase token backing the classification.
    pub phase: String,
    /// Whether [`forward_resume`] may proceed without destructive recovery.
    pub permits_forward_resume: bool,
    /// Fail-closed diagnostic when resolution is refused.
    pub diagnostic: Option<GHV>,
    /// Evidence level of the observation.
    pub evidence_level: String,
}

/// Classifies a (possibly partial) genesis against the presented request using
/// only on-disk evidence. It never mutates the namespace.
///
/// # Errors
/// Only sandbox containment failures surface as an `Err`; every resolvable
/// condition is captured in the returned classification.
pub fn classify_partial_resolution(
    root: &std::path::Path,
    request: &GenesisRequest,
) -> Result<PartialGenesisResolution, GenesisError> {
    let materials = inspect_materials(root, &request.owner_identity)?;

    // Foreign ownership and unexplained material are never safely resumable.
    if materials.owner_marker == OwnerMarkerObservation::Foreign {
        return Ok(partial(
            GenesisResolutionVerdict::GenesisConflict,
            &materials,
            Some(GHV::PartialResumeWrongOwner),
        ));
    }
    if !materials.unknown_entries.is_empty() {
        return Ok(partial(
            GenesisResolutionVerdict::GenesisHistoryUnknown,
            &materials,
            Some(GHV::PartialHistoryUnknownRecoveryRequired),
        ));
    }

    // A committed pointer requires the full lineage proof to classify.
    if materials.pointer_generation.is_some() {
        return match verify_genesis_lineage(root, request) {
            Ok(_) => Ok(partial(
                GenesisResolutionVerdict::GenesisForwardResumeEligible,
                &materials,
                None,
            )),
            Err(error) => {
                // Key the classification off the exact failed evidence check.
                #[allow(clippy::match_same_arms)]
                let (verdict, diagnostic) = match (error.ghv(), error.gnv()) {
                    (Some(GHV::HandoffRequestIdentityMismatch), _) => (
                        GenesisResolutionVerdict::GenesisConflict,
                        GHV::PartialResumeDifferentRequest,
                    ),
                    (Some(GHV::HandoffLockIdentityMismatch), _) => (
                        GenesisResolutionVerdict::GenesisConflict,
                        GHV::PartialResumeLockObjectReplaced,
                    ),
                    (
                        _,
                        Some(crate::gnv::GenesisNamespaceViolation::LockObjectMissingForRecovery),
                    ) => (
                        GenesisResolutionVerdict::GenesisConflict,
                        GHV::PartialResumeLockObjectReplaced,
                    ),
                    (
                        Some(
                            GHV::HandoffGenesisProofMissing
                            | GHV::HandoffGenesisProofNotV1
                            | GHV::HandoffHeadLineageBroken
                            | GHV::GenesisProofLocationUnverifiable,
                        ),
                        _,
                    ) => (
                        GenesisResolutionVerdict::GenesisCorrupted,
                        GHV::PartialResumeMaterialCorrupted,
                    ),
                    _ => (
                        GenesisResolutionVerdict::GenesisHistoryUnknown,
                        GHV::PartialHistoryUnknownRecoveryRequired,
                    ),
                };
                Ok(partial(verdict, &materials, Some(diagnostic)))
            }
        };
    }

    // No pointer: nothing here is durably committed.
    if materials.generation_files > 0 {
        // An orphan generation with no pointer is interrupted publication;
        // completing it would require guessing the lost publication state.
        return Ok(partial(
            GenesisResolutionVerdict::GenesisHistoryUnknown,
            &materials,
            Some(GHV::PartialHistoryUnknownRecoveryRequired),
        ));
    }
    if materials.candidate_files > 0 {
        return Ok(partial(
            GenesisResolutionVerdict::GenesisPreparedRecoveryRequired,
            &materials,
            Some(GHV::PartialResumeCandidateConflict),
        ));
    }
    if materials.lock_present {
        // Lock-only initialization stopped before any candidate. Re-running the
        // full admission is explicit recovery, not an in-place forward resume.
        return Ok(partial(
            GenesisResolutionVerdict::GenesisPreparedRecoveryRequired,
            &materials,
            Some(GHV::PartialResumeIdentityInsufficient),
        ));
    }

    // Genuinely empty: there is no partial genesis to resume; the fresh-admission
    // gate is the only authorized first step, never an implicit rebuild.
    Ok(partial(
        GenesisResolutionVerdict::GenesisHistoryUnknown,
        &materials,
        Some(GHV::PartialGenesisInferredFresh),
    ))
}

fn partial(
    verdict: GenesisResolutionVerdict,
    materials: &crate::durable::genesis::GenesisMaterialObservation,
    diagnostic: Option<GHV>,
) -> PartialGenesisResolution {
    let permits = verdict.permits_forward_resume();
    PartialGenesisResolution {
        verdict,
        phase: materials.phase().as_str().to_string(),
        permits_forward_resume: permits,
        diagnostic,
        evidence_level: if permits {
            "LOCAL_PARTIAL_GENESIS_RESOLUTION_VERIFIED".to_string()
        } else {
            "IN_MEMORY_RUNTIME_VERIFIED".to_string()
        },
    }
}

/// Safely resolves a partial genesis. The only permitted forward action is the
/// idempotent confirmation of an already-durable genesis; every incomplete,
/// conflicting or corrupted state returns its fail-closed diagnostic without
/// touching the filesystem.
///
/// # Errors
/// The classification's GHV diagnostic when forward resume is not provably safe.
pub fn forward_resume(
    root: &std::path::Path,
    request: &GenesisRequest,
) -> Result<GenesisReceiptQuery, GenesisError> {
    let resolution = classify_partial_resolution(root, request)?;
    if !resolution.permits_forward_resume {
        let code = resolution
            .diagnostic
            .unwrap_or(GHV::PartialHistoryUnknownRecoveryRequired);
        return Err(code.into());
    }
    // Safe resume is a pure read: confirm the same genesis from its retained
    // proof, consuming no permit and appending no protected business fact.
    replay_genesis_lineage(root, request)
}
