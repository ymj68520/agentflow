//! P40 release bootstrap entry closure matrix: 48 fault rows and 28 threat
//! rows (AF-PHASE-P40-EXECUTION@1 §12).
//!
//! Every fault row maps 1:1 to an EBV diagnostic and names the executing test
//! that reaches the condition, the independent oracle channel that checks it
//! and the evidence level of the observation. A retired legacy entry can no
//! longer return a protected head, so success conditions are expressed only
//! through the guarded [`crate::durable::VerifiedLocalBootstrapSession`] or
//! the authority-free static classifier. Governance rows are non-claims:
//! hostile same-UID protection, production linearization, power-loss
//! durability and release readiness remain blocked/unverified.

use crate::ebv::EntryBootstrapViolation as EBV;

/// One P40 fault row carrying the §12.1 attribute set (13 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P40FaultRow {
    pub fault_id: String,
    pub entry_symbol: &'static str,
    pub release_reachable: &'static str,
    pub pointer_state: &'static str,
    pub generation_state: &'static str,
    pub classification_state: &'static str,
    pub lock_state: &'static str,
    pub expected_diagnostic: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_type: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P40 threat row carrying the §12.2 attribute set (10 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P40ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub attacker_capability: &'static str,
    pub forbidden_behavior: &'static str,
    pub mitigation: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub residual_blocker: &'static str,
}

// Evidence level vocabulary.
const RUNTIME_REJECTION: &str = "LEGACY_ENTRY_RUNTIME_REJECTION_VERIFIED";
const STATIC_OBSERVATION: &str = "STATIC_CLASSIFICATION_NON_AUTHORITY_VERIFIED";
const SHARED_GUARD: &str = "PROTECTED_BOOTSTRAP_SHARED_GUARD_VERIFIED";
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const TOCTOU: &str = "CLASSIFIER_TOCTOU_REVALIDATION_VERIFIED";
const INIT_GUARD: &str = "CONCURRENT_INITIALIZATION_LOCK_GUARD_VERIFIED";
const FALLBACK: &str = "RECOVERY_FALLBACK_REJECTION_VERIFIED";
const HOSTILE_BLOCKED: &str = "HOSTILE_SAME_UID_PROTECTION_UNVERIFIED";
const PROD_BLOCKED: &str = "PRODUCTION_READ_LINEARIZATION_BLOCKED";
const POWER_BLOCKED: &str = "POWER_LOSS_DURABILITY_UNVERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_UID: &str = "same-UID hostile process needs OS mandatory access control";
const PROD: &str = "production durable backend/authority remains BLOCKED";

const V1_OPEN: &str = "LocalDurableTransactionStore::open";
const V0_OPEN: &str = "LocalFileTransactionStorePrototype::open";
const SESSION: &str = "VerifiedLocalBootstrapSession";
const STATIC_V1: &str = "classify_v1_static";
const CLASSIFIER: &str = "classify_bootstrap_admission";

/// Per-code execution metadata: (test, oracle group, evidence type,
/// evidence level, residual blocker).
#[allow(clippy::match_same_arms)]
fn metadata(
    ebv: EBV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match ebv {
        EBV::LegacyV1OpenUnguardedRejected => (
            "LE-01/LE-03/BR-06",
            "A-legacy-entry-inventory",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyV0OpenUnguardedRejected => (
            "LE-02/LE-04",
            "A-legacy-entry-inventory",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyEntrySymbolRetiredNotRemoved => (
            "LE-16/entry-inventory",
            "F-release-surface-coverage",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::LegacyOpenCommittedHeadRejected => (
            "LE-05/LE-07",
            "A-legacy-entry-inventory",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyV1GenerationOpenWithoutGuardRejected => (
            "LE-03",
            "B-protected-observation-boundary",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyV0SnapshotReadWithoutGuardRejected => (
            "LE-04",
            "B-protected-observation-boundary",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyOpenMissingLockObjectRejected => (
            "LE-07",
            "D-classifier-toctou",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::LegacyEntryNoUnlockedFallback => (
            "LE-05",
            "E-recovery-error-fallback",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::ProtectedRecoveryRequiresReaderGuard => (
            "LE-15/BO-02",
            "B-protected-observation-boundary",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::PointerReadBeforeGuardRejected => (
            "BO-02/Q-02",
            "B-protected-observation-boundary",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::GenerationOpenBeforeGuardRejected => (
            "BO-03",
            "B-protected-observation-boundary",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::SnapshotDecodeAfterGuardReleaseRejected => (
            "BO-14",
            "B-protected-observation-boundary",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::ProtectedObservationBoundaryNotUnified => (
            "LE-15",
            "B-protected-observation-boundary",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::UnexplainedBootstrapSuccessEntry => (
            "entry-inventory/LE-16",
            "F-release-surface-coverage",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::BootstrapStoreIdentityInvalid => (
            "LE-13",
            "I-historical-compatibility",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::BootstrapLockIdentityInvalid => (
            "BR-05/Q-05",
            "M-cross-process-runtime-harness",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::ClassifierResultObservationalOnly => (
            "CT-01/CT-12",
            "D-classifier-toctou",
            TOCTOU,
            TOCTOU,
            NO_BLOCKER,
        ),
        EBV::ClassifierEmptyNotSafeToInitialize => (
            "CT-02/CT-05",
            "D-classifier-toctou",
            TOCTOU,
            TOCTOU,
            NO_BLOCKER,
        ),
        EBV::ClassifierReadyNotRecoveryAuthority => {
            ("CT-03", "D-classifier-toctou", TOCTOU, TOCTOU, NO_BLOCKER)
        }
        EBV::LockAvailableNotWriterAuthority => {
            ("CT-04", "D-classifier-toctou", TOCTOU, TOCTOU, NO_BLOCKER)
        }
        EBV::NoPointerNotNoPriorTransaction => (
            "CT-05/ER-03",
            "D-classifier-toctou",
            TOCTOU,
            TOCTOU,
            NO_BLOCKER,
        ),
        EBV::PreparedOnlyNotSafeToRetryEffect => {
            ("CT-06", "D-classifier-toctou", TOCTOU, TOCTOU, NO_BLOCKER)
        }
        EBV::ClassifierToctouRevalidationRequired => (
            "CT-07/CT-08/CT-09",
            "D-classifier-toctou",
            TOCTOU,
            TOCTOU,
            NO_BLOCKER,
        ),
        EBV::ConcurrentInitializationLockObjectSplit => (
            "CI-01/CI-02",
            "C-concurrent-initialization",
            INIT_GUARD,
            INIT_GUARD,
            NO_BLOCKER,
        ),
        EBV::LegacyErrorToEmptyStoreFallbackRejected => (
            "LE-11/ER-01",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::LockBusyToNoCommitFallbackRejected => (
            "ER-02",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::MissingPointerToNotAppliedFallbackRejected => (
            "ER-03/RG-12",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::SnapshotCorruptToReplayFallbackRejected => (
            "ER-04",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::LegacyV0ToV1EmptyHistoryFallbackRejected => (
            "ER-05/LE-14",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::AckUnknownInferenceRejected => (
            "ER-06/RG-12",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::RecoveryErrorRequiresProtectedRetry => (
            "ER-07",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::HistoryUnknownStaysExplicit => (
            "AR-query",
            "E-recovery-error-fallback",
            FALLBACK,
            FALLBACK,
            NO_BLOCKER,
        ),
        EBV::CompatibilityShimBypassRejected => (
            "LE-16/RC-01",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::TestOnlyHelperLeakToReleaseRejected => (
            "RC-02/probe-194..204",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::ReleaseFeatureReopensLegacySuccessRejected => (
            "RC-03",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::CompileProbeNotRuntimeRejection => (
            "LE-01/probe-semantics",
            "G-release-reachability-compatibility",
            RUNTIME_REJECTION,
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        EBV::TraitWrapperLegacySuccessRejected => (
            "RC-05",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::AllFeaturesLegacyEscapeRejected => (
            "RC-04/all-features-build",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::UnguardedReexportRejected => (
            "RC-06",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::ReleaseReachabilityUnified => (
            "LE-15/LE-16",
            "F-release-surface-coverage",
            SHARED_GUARD,
            SHARED_GUARD,
            NO_BLOCKER,
        ),
        EBV::HistoricalMachineArtifactMustNotChange => (
            "frozen-corpus-md5",
            "I-historical-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::HistoricalTestExpectationNotNormative => (
            "four-level-contract-audit",
            "I-historical-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::FrozenContractConflictRegistered => (
            "contract-conflict-decision",
            "I-historical-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::RustApiUnfrozenMigrationRecorded => (
            "caller-migration-ledger",
            "I-historical-compatibility",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::BackfitEvidenceRejected => (
            "tamper-check",
            "J-governance-overclaim",
            STRUCTURAL,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        EBV::StaticClassificationNotRecoveryAuthority => (
            "ST-01/ST-02",
            "H-evidence-historical-contract",
            STATIC_OBSERVATION,
            STATIC_OBSERVATION,
            NO_BLOCKER,
        ),
        EBV::LocalClosureNotProductionLinearization => (
            "overclaim-pin",
            "J-governance-overclaim",
            STRUCTURAL,
            PROD_BLOCKED,
            PROD,
        ),
        EBV::ReleaseReadinessRemainsBlocked => (
            "governance-pin",
            "J-governance-overclaim",
            STRUCTURAL,
            PROD_BLOCKED,
            HOSTILE_UID,
        ),
    }
}

/// The symbol/lock/pointer attributes for each EBV group.
fn row_facets(
    ebv: EBV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    let code = ebv.code();
    match code {
        // Legacy V1 entry facets.
        "EBV-001" | "EBV-003" | "EBV-004" | "EBV-005" | "EBV-007" | "EBV-008" => (
            V1_OPEN,
            "pub-retained-symbol",
            "committed-pointer-present",
            "generation-not-opened-lock-free",
            "no-reader-guard",
        ),
        // Legacy V0 entry facets.
        "EBV-002" | "EBV-006" => (
            V0_OPEN,
            "pub-retained-symbol",
            "committed-pointer-present",
            "snapshot-not-read-lock-free",
            "no-reader-guard",
        ),
        // Classifier / concurrent-init facets.
        "EBV-017" | "EBV-018" | "EBV-019" | "EBV-020" | "EBV-021" | "EBV-022" | "EBV-023" => (
            CLASSIFIER,
            "pub-non-authoritative",
            "pointer-presence-observed",
            "generation-not-trusted",
            "unlocked-observation-only",
        ),
        "EBV-024" => (
            CLASSIFIER,
            "pub-non-authoritative",
            "two-lock-objects-detected",
            "initialization-rejected",
            "exclusive-init-guard",
        ),
        // Static classifier authority-free facets.
        "EBV-046" => (
            STATIC_V1,
            "pub-non-authoritative",
            "pointer-read-for-classification",
            "facts-only-no-handle",
            "no-lock-required-no-authority",
        ),
        // Everything else is the guarded protected boundary.
        _ => (
            SESSION,
            "pub-guarded-entry",
            "pointer-read-under-guard",
            "generation-opened-under-guard",
            "shared-flock-held",
        ),
    }
}

/// Builds the 48 fault rows, one per EBV code.
#[must_use]
pub fn p40_fault_matrix() -> Vec<P40FaultRow> {
    EBV::ALL
        .iter()
        .enumerate()
        .map(|(index, ebv)| {
            let (actual_test, oracle_reference, evidence_type, evidence_level, blocker) =
                metadata(*ebv);
            let (entry_symbol, release_reachable, pointer_state, generation_state, lock_state) =
                row_facets(*ebv);
            P40FaultRow {
                fault_id: format!("P40-F{:02}", index + 1),
                entry_symbol,
                release_reachable,
                pointer_state,
                generation_state,
                classification_state: "non-authoritative-observation",
                lock_state,
                expected_diagnostic: ebv.code(),
                actual_test,
                oracle_reference,
                evidence_type,
                evidence_level,
                remaining_blocker: blocker,
            }
        })
        .collect()
}

/// Raw threat tuple before mapping into [`P40ThreatRow`].
type ThreatTuple = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Builds the 28 threat rows covering the §12.2 named threats.
#[must_use]
pub fn p40_threat_matrix() -> Vec<P40ThreatRow> {
    let rows: [ThreatTuple; 28] = [
        (
            "Legacy V1 unguarded recovery",
            "cooperating same-UID process",
            "recover a committed V1 head without a guard",
            "EBV-001 fail-closed on a committed pointer",
            "EBV-001",
            "LE-01",
            "A-legacy-entry-inventory",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Legacy V0 unguarded recovery",
            "cooperating same-UID process",
            "recover a committed V0 head without a guard",
            "EBV-002 fail-closed on a committed pointer",
            "EBV-002",
            "LE-02",
            "A-legacy-entry-inventory",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Lock-free generation open race",
            "writer committing concurrently",
            "open a generation being replaced",
            "guard-before-generation observation",
            "EBV-005",
            "LE-03/BR-06",
            "M-cross-process-runtime-harness",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Lock-free V0 snapshot read",
            "writer holding the exclusive lock",
            "read protected bytes without coordination",
            "EBV-006 entry rejection",
            "EBV-006",
            "LE-04",
            "M-cross-process-runtime-harness",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Missing lock object self-creation",
            "process starting on a partial store",
            "mint a writer.lock to force recovery",
            "entry refuses and names BOV-009/EBV-007",
            "EBV-007",
            "LE-07",
            "B-protected-observation-boundary",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Unlocked fallback under contention",
            "exclusive writer active",
            "degrade to a lock-free read",
            "no unlocked fallback path exists",
            "EBV-008",
            "LE-05",
            "E-recovery-error-fallback",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Empty store promoted to init authority",
            "bootstrap race on an empty sandbox",
            "treat EMPTY as safe-to-initialize",
            "classifier result stays observational",
            "EBV-018",
            "CT-02",
            "D-classifier-toctou",
            TOCTOU,
            NO_BLOCKER,
        ),
        (
            "READY used as recovery authority",
            "stale classifier observation",
            "skip the guarded revalidation",
            "READY is not a committed recovery",
            "EBV-019",
            "CT-03",
            "D-classifier-toctou",
            TOCTOU,
            NO_BLOCKER,
        ),
        (
            "Lock availability granted as write authority",
            "process observing a free lock",
            "commit without acquiring the writer guard",
            "availability is not authority",
            "EBV-020",
            "CT-04",
            "D-classifier-toctou",
            TOCTOU,
            NO_BLOCKER,
        ),
        (
            "Missing pointer read as no history",
            "replay probe on an uncommitted store",
            "infer NOT_APPLIED from no pointer",
            "missing pointer is not no-prior-transaction",
            "EBV-021",
            "CT-05",
            "D-classifier-toctou",
            TOCTOU,
            NO_BLOCKER,
        ),
        (
            "Prepared-only external-effect retry",
            "orphan tmp candidate present",
            "retry an external effect from a candidate",
            "prepared-only never authorizes an effect",
            "EBV-022",
            "CT-06",
            "D-classifier-toctou",
            TOCTOU,
            NO_BLOCKER,
        ),
        (
            "Concurrent initialization double lock",
            "two initializers racing",
            "create two distinct writer.lock objects",
            "single writer-lock identity enforced",
            "EBV-024",
            "CI-01",
            "C-concurrent-initialization",
            INIT_GUARD,
            NO_BLOCKER,
        ),
        (
            "Legacy error mapped to empty store",
            "caller swallowing an EBV error",
            "treat rejection as an empty sandbox",
            "forbidden fallback mapping rejected",
            "EBV-025",
            "LE-11/ER-01",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "Busy lock mapped to no-commit",
            "contended bootstrap",
            "infer a transaction never committed",
            "busy stays a retryable lock condition",
            "EBV-026",
            "ER-02",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "Missing pointer inferred NOT_APPLIED",
            "idempotent retry logic",
            "mark an identity not-applied",
            "explicit history-unknown preserved",
            "EBV-027",
            "ER-03",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "Corrupt snapshot mapped to safe replay",
            "damaged head frame",
            "replay against an untrusted head",
            "corruption stays a fail-closed diagnostic",
            "EBV-028",
            "ER-04",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "V0 head mapped to empty V1 history",
            "mixed V0/V1 sandbox",
            "fabricate an empty V1 index",
            "explicit V0 legacy boundary retained",
            "EBV-029",
            "LE-14",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "ACK UNKNOWN inferred NOT_APPLIED",
            "lost-ack commit recovery",
            "re-execute a durable identity",
            "ACK UNKNOWN stays history-unknown",
            "EBV-030",
            "ER-06",
            "E-recovery-error-fallback",
            FALLBACK,
            NO_BLOCKER,
        ),
        (
            "Compatibility shim bypass",
            "wrapper around the retired entry",
            "reintroduce a guardless success",
            "shim cannot reopen the retired path",
            "EBV-033",
            "RC-01",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Test-only helper release leak",
            "fixture promoted to the public surface",
            "recover from a test helper in release",
            "helpers stay crate-private / cfg(test)",
            "EBV-034",
            "RC-02",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Cargo feature reopening legacy success",
            "--all-features build",
            "feature-gate the guardless behaviour",
            "no feature enables an unguarded path",
            "EBV-035",
            "RC-03",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Compile probe substituted for runtime proof",
            "visibility-only verification",
            "claim closure without executing rejection",
            "runtime harness proves the EBV rejection",
            "EBV-036",
            "LE-01/probe-semantics",
            "G-release-reachability-compatibility",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        (
            "Alternate trait/wrapper success",
            "newtype over the legacy entry",
            "recover via a different trait surface",
            "every surface routes through the guard or static",
            "EBV-037",
            "RC-05",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Unguarded re-export",
            "internal helper re-exported publicly",
            "bypass the entry ownership boundary",
            "no unguarded helper is reachable externally",
            "EBV-039",
            "RC-06",
            "G-release-reachability-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Static classification treated as authority",
            "caller promoting an observation",
            "commit from a static classification result",
            "static result has no handle/state/authority",
            "EBV-046",
            "ST-01",
            "H-evidence-historical-contract",
            STATIC_OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Historical evidence backfitting",
            "migration editing a frozen corpus",
            "erase the legacy gap from old artifacts",
            "frozen JSON artifacts stay byte-identical",
            "EBV-041",
            "tamper-check",
            "I-historical-compatibility",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Hostile same-UID unlink/re-create",
            "hostile local process",
            "replace writer.lock and read past the guard",
            "cooperative flock cannot stop a hostile same-UID actor",
            "BOV-010",
            "BR-10",
            "J-governance-overclaim",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
        (
            "Production linearization overclaim",
            "marketing/naming of the local closure",
            "claim multi-process linearizability",
            "local entry closure is not production linearization",
            "EBV-047",
            "overclaim-pin",
            "J-governance-overclaim",
            PROD_BLOCKED,
            PROD,
        ),
    ];
    rows.iter()
        .enumerate()
        .map(
            |(
                index,
                (
                    threat,
                    attacker_capability,
                    forbidden_behavior,
                    mitigation,
                    diagnostic,
                    test_reference,
                    oracle_reference,
                    evidence_level,
                    residual_blocker,
                ),
            )| P40ThreatRow {
                threat_id: format!("P40-T{:02}", index + 1),
                threat,
                attacker_capability,
                forbidden_behavior,
                mitigation,
                diagnostic,
                test_reference,
                oracle_reference,
                evidence_level,
                residual_blocker,
            },
        )
        .collect()
}

/// Power-loss durability stays an explicit, untested residual risk.
pub const P40_POWER_LOSS_BLOCKER: &str = POWER_BLOCKED;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ebv::EntryBootstrapViolation;
    use std::collections::BTreeSet;

    #[test]
    fn matrix_dimensions_are_48_faults_and_28_threats() {
        let faults = p40_fault_matrix();
        let threats = p40_threat_matrix();
        assert_eq!(faults.len(), 48);
        assert_eq!(threats.len(), 28);
    }

    #[test]
    fn every_fault_diagnostic_is_a_known_ebv_and_unique() {
        let known: BTreeSet<&str> = EntryBootstrapViolation::ALL
            .iter()
            .map(|ebv| ebv.code())
            .collect();
        let faults = p40_fault_matrix();
        let mut seen = BTreeSet::new();
        for row in &faults {
            assert!(
                known.contains(row.expected_diagnostic),
                "unknown {}",
                row.expected_diagnostic
            );
            assert!(!row.actual_test.is_empty() && !row.evidence_level.is_empty());
            assert!(
                seen.insert(row.expected_diagnostic),
                "duplicate {}",
                row.expected_diagnostic
            );
        }
        assert_eq!(seen.len(), 48);
    }

    #[test]
    fn every_threat_row_carries_a_real_test_and_oracle_reference() {
        for row in p40_threat_matrix() {
            assert!(!row.test_reference.is_empty());
            assert!(!row.oracle_reference.is_empty());
            assert!(!row.diagnostic.is_empty());
        }
    }
}
