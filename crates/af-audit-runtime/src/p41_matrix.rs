//! P41 store genesis admission matrix: 56 fault rows and 32 threat rows
//! (AF-PHASE-P41-EXECUTION@1 §15).
//!
//! Every fault row maps 1:1 to a GNV diagnostic and names the executing test
//! that reaches the condition, the independent oracle group that checks it,
//! the evidence level and any residual blocker. Success conditions exist only
//! through the sealed [`crate::durable::genesis::admit_fresh_genesis`] gate and
//! the held-flock genesis lock; an observational hint can never authorize a
//! genesis. Governance rows are non-claims: hostile same-UID protection,
//! production trust and power-loss durability remain blocked/unverified.

use crate::gnv::GenesisNamespaceViolation as GNV;

// Evidence level vocabulary (§21.3).
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const IN_MEMORY: &str = "IN_MEMORY_RUNTIME_VERIFIED";
const ADMISSION: &str = "LOCAL_GENESIS_ADMISSION_VERIFIED";
const LOCK_CREATE: &str = "LOCAL_EXCLUSIVE_LOCK_CREATION_OBSERVED";
const PUBLICATION: &str = "LOCAL_GENESIS_PUBLICATION_OBSERVED";
const ACK_ORDER: &str = "LOCAL_GENESIS_ACK_ORDERING_VERIFIED";
const REPLAY: &str = "LOCAL_GENESIS_REPLAY_VERIFIED";
const CONCURRENT: &str = "LOCAL_CONCURRENT_INITIALIZER_EXCLUSION_VERIFIED";
const RECOVERY: &str = "LOCAL_GENESIS_RECOVERY_OBSERVED";
const LEGACY: &str = "LEGACY_HISTORY_BOUNDARY_VERIFIED";
const POWER_BLOCKED: &str = "POWER_LOSS_GENESIS_DURABILITY_UNVERIFIED";
const HOSTILE_BLOCKED: &str = "HOSTILE_GENESIS_TAMPERING_UNVERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_UID: &str = "same-UID hostile process needs OS mandatory access control";
const POWER: &str = "real power-loss/host-crash durability remains UNVERIFIED";
const PROD: &str = "local genesis identity is not production trust or an external identity";

// Oracle groups (§17.1, ten groups summing to 224).
const A_ENTRY: &str = "A-genesis-entry-observation";
const B_FRESH: &str = "B-fresh-namespace-admission";
const C_LOCK: &str = "C-lock-owner-identity";
const D_PUBLICATION: &str = "D-atomic-genesis-publication";
const E_RECOVERY: &str = "E-genesis-recovery-ack";
const F_REPLAY: &str = "F-replay-conflict";
const G_CONCURRENT: &str = "G-concurrent-initializers";
const H_LEGACY: &str = "H-legacy-compatibility";
const I_SANDBOX: &str = "I-sandbox-resource";
const J_GOVERNANCE: &str = "J-governance";

/// One P41 fault row (§15.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P41FaultRow {
    pub fault_id: String,
    pub store_namespace: &'static str,
    pub genesis_request_identity: &'static str,
    pub owner_identity: &'static str,
    pub lock_identity: &'static str,
    pub candidate_identity: &'static str,
    pub publication_phase: &'static str,
    pub pointer_state: &'static str,
    pub generation_state: &'static str,
    pub sync_state: &'static str,
    pub ack_state: &'static str,
    pub expected_diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P41 threat row (§15.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P41ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// Per-GNV execution metadata: (test, oracle group, evidence level, blocker).
#[allow(clippy::match_same_arms)]
fn metadata(gnv: GNV) -> (&'static str, &'static str, &'static str, &'static str) {
    match gnv {
        // GNV-001..008 genesis admission.
        GNV::EmptyObservationNotGenesisAuthority => {
            ("GAP-01/GAP-03", A_ENTRY, IN_MEMORY, NO_BLOCKER)
        }
        GNV::FreshNamespaceAdmissionRequired => {
            ("FI-02/happy-path", B_FRESH, ADMISSION, NO_BLOCKER)
        }
        GNV::SandboxAdmissionNotApproved => ("SC-01/FI-01", B_FRESH, ADMISSION, NO_BLOCKER),
        GNV::StoreNamespaceNotApproved => ("SC-05", B_FRESH, ADMISSION, NO_BLOCKER),
        GNV::PathTraversalRejected => ("SC-05", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::SymlinkEscapeRejected => ("LK-11/SC-04", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::UnknownDurableMaterialPresent => ("SC-02/SC-03", B_FRESH, ADMISSION, NO_BLOCKER),
        GNV::GenesisAdmissionForged => ("entry-inventory", A_ENTRY, STRUCTURAL, NO_BLOCKER),
        // GNV-009..016 lock / namespace identity.
        GNV::LockObjectCreateNewRequired => ("LK-01/FI-03", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        GNV::LockObjectAlreadyExists => ("LK-03/LK-04/FI-04", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        GNV::LockObjectReuseIdentityMismatch => ("LK-06/GAP-07", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        GNV::LockObjectOverwriteRejected => ("LK-09", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        GNV::LockInodeMismatch => ("LK-10/GI-07", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        GNV::LockDomainSplit => ("GAP-02/LK-02", G_CONCURRENT, CONCURRENT, NO_BLOCKER),
        GNV::LockObjectMissingForRecovery => ("LK-12/FI-06", E_RECOVERY, RECOVERY, NO_BLOCKER),
        GNV::LockNotUnlinkedOnRelease => ("LK-07/LK-08", C_LOCK, LOCK_CREATE, NO_BLOCKER),
        // GNV-017..024 candidate / publication.
        GNV::GenesisCandidateIncomplete => ("FI-09", D_PUBLICATION, PUBLICATION, NO_BLOCKER),
        GNV::GenesisSnapshotEncodeFailed => ("FI-10", D_PUBLICATION, PUBLICATION, NO_BLOCKER),
        GNV::GenesisCandidateWriteFailed => ("FI-11/FI-12", D_PUBLICATION, PUBLICATION, NO_BLOCKER),
        GNV::GenesisFileSyncFailed => ("FI-13/FI-14", D_PUBLICATION, ACK_ORDER, NO_BLOCKER),
        GNV::GenerationPublicationFailed => ("FI-15/FI-16", D_PUBLICATION, PUBLICATION, NO_BLOCKER),
        GNV::PointerPublicationFailed => ("GAP-05/FI-17", D_PUBLICATION, PUBLICATION, NO_BLOCKER),
        GNV::FinalDirectorySyncFailed => ("FI-19", D_PUBLICATION, ACK_ORDER, NO_BLOCKER),
        GNV::GenesisPublicationNotAtomic => {
            ("happy-path/CG-09", D_PUBLICATION, PUBLICATION, NO_BLOCKER)
        }
        // GNV-025..032 recovery / ACK.
        GNV::PartialGenesisNotFresh => ("GAP-03/GI-10/CG-02..08", E_RECOVERY, RECOVERY, NO_BLOCKER),
        GNV::MissingPointerNotNeverInitialized => {
            ("forbidden-inference-1", E_RECOVERY, IN_MEMORY, NO_BLOCKER)
        }
        GNV::LockExistsNotGenesisCommitted => {
            ("forbidden-inference-2", E_RECOVERY, IN_MEMORY, NO_BLOCKER)
        }
        GNV::LockAvailableNotSafeToInitialize => (
            "FI-05/forbidden-inference-3",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        GNV::OwnerMarkerNotAuthority => (
            "GAP-04/forbidden-inference-4",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        GNV::AckMissingNotNotApplied => (
            "GI-08/forbidden-inference-5",
            E_RECOVERY,
            REPLAY,
            NO_BLOCKER,
        ),
        GNV::PreparedCandidateNotEmptyStore => (
            "SC-06/forbidden-inference-6",
            E_RECOVERY,
            RECOVERY,
            NO_BLOCKER,
        ),
        GNV::GenesisAckBeforeSyncRejected => ("FI-20/GI-08", E_RECOVERY, ACK_ORDER, POWER),
        // GNV-033..040 replay / conflict.
        GNV::DuplicateGenesisIdentity => ("GAP-06", F_REPLAY, REPLAY, NO_BLOCKER),
        GNV::SameGenesisDifferentMaterialConflict => ("GI-03/GI-16", F_REPLAY, REPLAY, NO_BLOCKER),
        GNV::GenesisRequestIdentityMissing => ("SC-05", F_REPLAY, STRUCTURAL, NO_BLOCKER),
        GNV::DifferentRequestSameStoreConflict => {
            ("GI-04/GI-13/GAP-08", F_REPLAY, REPLAY, NO_BLOCKER)
        }
        GNV::ConcurrentInitializerExcluded => {
            ("LK-02/LK-14/GI-05", G_CONCURRENT, CONCURRENT, NO_BLOCKER)
        }
        GNV::ForeignOwnerMarkerRejected => ("LK-05/GI-06", C_LOCK, ADMISSION, NO_BLOCKER),
        GNV::GenesisReplayReturnsSameIdentity => {
            ("GI-02/GI-09/CG-10/CG-11", F_REPLAY, REPLAY, NO_BLOCKER)
        }
        GNV::GenesisReceiptIdentityMismatch => ("GI-11/GI-12", F_REPLAY, RECOVERY, NO_BLOCKER),
        // GNV-041..048 legacy / classification.
        GNV::LegacyV0GenesisFabricationRejected => ("GI-14/LC-v0", H_LEGACY, LEGACY, NO_BLOCKER),
        GNV::LegacyV1ImplicitMigrationRejected => ("LC-provenance", H_LEGACY, LEGACY, NO_BLOCKER),
        GNV::LegacyV0ReinitRejected => ("forbidden-inference-7", H_LEGACY, LEGACY, NO_BLOCKER),
        GNV::EmptyIndexFabricationRejected => ("LC-legacy-replay", H_LEGACY, LEGACY, NO_BLOCKER),
        GNV::LegacyStoreReadOnlyBoundary => ("LC-v0", H_LEGACY, LEGACY, NO_BLOCKER),
        GNV::StaleClassifierReuseRejected => ("GAP-01", A_ENTRY, IN_MEMORY, NO_BLOCKER),
        GNV::ExistingValidLegacyStoreDistinguished => {
            ("LC-provenance", H_LEGACY, LEGACY, NO_BLOCKER)
        }
        GNV::GenesisHistoryUnknownRecoveryRequired => {
            ("GI-11/LK-09", E_RECOVERY, RECOVERY, NO_BLOCKER)
        }
        // GNV-049..053 sandbox / resource.
        GNV::SandboxByteBudgetExceeded => ("LC-budget", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::SandboxFileBudgetExceeded => ("LC-budget", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::SnapshotSizeBudgetExceeded => ("LC-budget", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::TransactionBudgetExceeded => ("LC-budget", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        GNV::CapacityFailureNoSuccessAck => ("LC-budget", I_SANDBOX, STRUCTURAL, NO_BLOCKER),
        // GNV-054..056 governance / overclaim.
        GNV::LocalGenesisNotProductionTrust => ("governance-pin", J_GOVERNANCE, STRUCTURAL, PROD),
        GNV::PowerLossGenesisDurabilityOverclaim => {
            ("governance-pin", J_GOVERNANCE, POWER_BLOCKED, POWER)
        }
        GNV::HostileSameUidGenesisProtectionOverclaim => {
            ("governance-pin", J_GOVERNANCE, HOSTILE_BLOCKED, HOSTILE_UID)
        }
    }
}

/// State-machine facets derived from the GNV group for the fault row.
#[allow(clippy::match_same_arms)]
fn facets(
    gnv: GNV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    let code = gnv.code();
    match code {
        // Lock/identity group.
        c if ("GNV-009"..="GNV-016").contains(&c) => (
            "admitted-namespace",
            "explicit-request-present",
            "owner-marker-validated",
            "O_EXCL-plus-held-flock",
            "not-yet-built",
            "lock-domain-established",
            "no-pointer",
        ),
        // Candidate/publication group.
        c if ("GNV-017"..="GNV-024").contains(&c) => (
            "admitted-namespace",
            "explicit-request-bound",
            "owner-bound-under-lock",
            "held-exclusive-lock",
            "generation-1-candidate",
            "publication-in-progress",
            "sync-bracketed",
        ),
        // Recovery/ACK group.
        c if ("GNV-025"..="GNV-032").contains(&c) => (
            "partial-or-published-namespace",
            "request-revalidated",
            "owner-observed",
            "lock-retained",
            "candidate-or-generation-present",
            "interrupted-or-published",
            "sync-state-observed",
        ),
        // Replay/conflict group.
        c if ("GNV-033"..="GNV-040").contains(&c) => (
            "committed-namespace",
            "request-identity-compared",
            "owner-bound",
            "stable-lock-domain",
            "generation-1-recovered",
            "pointer-published",
            "required-sync-completed",
        ),
        // Legacy/classification group.
        c if ("GNV-041"..="GNV-048").contains(&c) => (
            "legacy-namespace",
            "no-genesis-request-match",
            "legacy-owner",
            "legacy-lock",
            "v0-or-v1-head",
            "legacy-pointer",
            "legacy-sync",
        ),
        // Sandbox/resource group.
        c if ("GNV-049"..="GNV-053").contains(&c) => (
            "admitted-namespace",
            "explicit-request-present",
            "owner-validated",
            "held-lock",
            "budget-checked-candidate",
            "budget-gated",
            "sync-budgeted",
        ),
        // Governance group.
        c if ("GNV-054"..="GNV-056").contains(&c) => (
            "any-namespace",
            "local-request-only",
            "local-owner",
            "cooperative-lock",
            "local-candidate",
            "local-publication",
            "local-sync-only",
        ),
        // Admission group (GNV-001..008).
        _ => (
            "freshness-checked-namespace",
            "required-not-derived-from-hint",
            "owner-marker-gated",
            "lock-not-self-created",
            "no-candidate-without-admission",
            "no-pointer-without-admission",
            "no-sync-without-admission",
        ),
    }
}

/// Builds the 56 fault rows, one per GNV code.
#[must_use]
pub fn p41_fault_matrix() -> Vec<P41FaultRow> {
    GNV::ALL
        .iter()
        .enumerate()
        .map(|(index, gnv)| {
            let (test_reference, oracle_reference, evidence_level, remaining_blocker) =
                metadata(*gnv);
            let (
                store_namespace,
                genesis_request_identity,
                owner_identity,
                lock_identity,
                candidate_identity,
                publication_phase,
                sync_state,
            ) = facets(*gnv);
            let pointer_state = if matches!(
                *gnv,
                GNV::GenesisReplayReturnsSameIdentity
                    | GNV::GenesisAckBeforeSyncRejected
                    | GNV::DifferentRequestSameStoreConflict
                    | GNV::DuplicateGenesisIdentity
                    | GNV::SameGenesisDifferentMaterialConflict
                    | GNV::GenesisReceiptIdentityMismatch
            ) {
                "pointer-published"
            } else {
                "pointer-not-published"
            };
            let generation_state = if matches!(
                *gnv,
                GNV::GenesisReplayReturnsSameIdentity
                    | GNV::DifferentRequestSameStoreConflict
                    | GNV::DuplicateGenesisIdentity
            ) {
                "generation-1-present"
            } else {
                "generation-gated"
            };
            let ack_state = if *gnv == GNV::GenesisAckBeforeSyncRejected {
                "ACK-withheld-until-sync"
            } else if evidence_level == REPLAY {
                "ACK-idempotent-replay"
            } else {
                "ACK-after-required-sync"
            };
            P41FaultRow {
                fault_id: format!("P41-F{:02}", index + 1),
                store_namespace,
                genesis_request_identity,
                owner_identity,
                lock_identity,
                candidate_identity,
                publication_phase,
                pointer_state,
                generation_state,
                sync_state,
                ack_state,
                expected_diagnostic: gnv.code(),
                test_reference,
                oracle_reference,
                evidence_level,
                remaining_blocker,
            }
        })
        .collect()
}

/// Raw threat tuple before mapping into [`P41ThreatRow`].
type ThreatTuple = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Builds the 32 threat rows covering the §15.2 named threats.
#[must_use]
pub fn p41_threat_matrix() -> Vec<P41ThreatRow> {
    let rows: [ThreatTuple; 32] = [
        (
            "Empty hint promoted to genesis authority",
            "GNV-001",
            "GAP-01",
            A_ENTRY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Unapproved genesis in an unknown namespace",
            "GNV-004",
            "SC-05",
            B_FRESH,
            ADMISSION,
            NO_BLOCKER,
        ),
        (
            "Path traversal in the store root",
            "GNV-005",
            "SC-05",
            I_SANDBOX,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Symlink escape through a sandbox entry",
            "GNV-006",
            "LK-11/SC-04",
            I_SANDBOX,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Genesis over unexplained durable material",
            "GNV-007",
            "SC-02",
            B_FRESH,
            ADMISSION,
            NO_BLOCKER,
        ),
        (
            "Forged sealed genesis admission",
            "GNV-008",
            "entry-inventory",
            A_ENTRY,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Lock created without O_EXCL first-creation semantics",
            "GNV-009",
            "LK-01",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Two initializers creating distinct lock objects",
            "GNV-014",
            "GAP-02/LK-02",
            G_CONCURRENT,
            CONCURRENT,
            NO_BLOCKER,
        ),
        (
            "Adopting a foreign-namespace lock object",
            "GNV-011",
            "LK-06/GAP-07",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Overwriting an existing lock to self-create a domain",
            "GNV-012",
            "LK-09",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Lock path alias resolving to a different inode",
            "GNV-013",
            "LK-10/GI-07",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Committed store with a missing lock object",
            "GNV-015",
            "LK-12",
            E_RECOVERY,
            RECOVERY,
            NO_BLOCKER,
        ),
        (
            "Unlinking the stable lock on normal release",
            "GNV-016",
            "LK-07/LK-08",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Incomplete genesis candidate missing bound identity",
            "GNV-017",
            "FI-09",
            D_PUBLICATION,
            PUBLICATION,
            NO_BLOCKER,
        ),
        (
            "Genesis candidate write/sync failure",
            "GNV-019/GNV-020",
            "FI-11..FI-14",
            D_PUBLICATION,
            PUBLICATION,
            NO_BLOCKER,
        ),
        (
            "Lock replacement during genesis publication",
            "GNV-013",
            "LK-10",
            C_LOCK,
            LOCK_CREATE,
            NO_BLOCKER,
        ),
        (
            "Genesis pointer missing after candidate publication",
            "GNV-022",
            "GAP-05/FI-17",
            D_PUBLICATION,
            PUBLICATION,
            NO_BLOCKER,
        ),
        (
            "Split identity/state publication window",
            "GNV-024",
            "happy-path/CG-09",
            D_PUBLICATION,
            PUBLICATION,
            NO_BLOCKER,
        ),
        (
            "Partial initialization rebuilt as a fresh empty store",
            "GNV-025",
            "GAP-03/CG-02..08",
            E_RECOVERY,
            RECOVERY,
            NO_BLOCKER,
        ),
        (
            "NO_POINTER inferred as NEVER_INITIALIZED",
            "GNV-026",
            "forbidden-inference-1",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Lock file inferred as genesis committed",
            "GNV-027",
            "forbidden-inference-2",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Available lock inferred as safe to initialize",
            "GNV-028",
            "forbidden-inference-3",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Owner marker treated as sufficient authority",
            "GNV-029",
            "GAP-04",
            E_RECOVERY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Missing ACK inferred as genesis not applied",
            "GNV-030",
            "GI-08",
            E_RECOVERY,
            REPLAY,
            NO_BLOCKER,
        ),
        (
            "Prepared candidate inferred as an empty new store",
            "GNV-031",
            "SC-06",
            E_RECOVERY,
            RECOVERY,
            NO_BLOCKER,
        ),
        (
            "Success ACK returned before required syncs",
            "GNV-032",
            "FI-20",
            E_RECOVERY,
            ACK_ORDER,
            POWER,
        ),
        (
            "Second distinct genesis for one namespace",
            "GNV-033",
            "GAP-06",
            F_REPLAY,
            REPLAY,
            NO_BLOCKER,
        ),
        (
            "Same genesis identity bound to different material",
            "GNV-034",
            "GI-03/GI-16",
            F_REPLAY,
            REPLAY,
            NO_BLOCKER,
        ),
        (
            "Foreign owner during genesis replay",
            "GNV-038",
            "GI-06",
            F_REPLAY,
            ADMISSION,
            NO_BLOCKER,
        ),
        (
            "Legacy V0/V1 store fabricated as a verified genesis",
            "GNV-041/GNV-042",
            "GI-14/LC",
            H_LEGACY,
            LEGACY,
            NO_BLOCKER,
        ),
        (
            "Hostile same-UID replacement of genesis material",
            "GNV-056",
            "governance-pin",
            J_GOVERNANCE,
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
        (
            "Local genesis claimed as production/power-loss durable",
            "GNV-054/GNV-055",
            "governance-pin",
            J_GOVERNANCE,
            POWER_BLOCKED,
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
                    diagnostic,
                    test_reference,
                    oracle_reference,
                    evidence_level,
                    remaining_blocker,
                ),
            )| {
                P41ThreatRow {
                    threat_id: format!("P41-T{:02}", index + 1),
                    threat,
                    diagnostic,
                    test_reference,
                    oracle_reference,
                    evidence_level,
                    remaining_blocker,
                }
            },
        )
        .collect()
}

/// Hostile same-UID isolation stays an explicit, unverified residual risk.
pub const P41_HOSTILE_SAME_UID_BLOCKER: &str = HOSTILE_BLOCKED;
/// Power-loss genesis durability stays an explicit, unverified residual risk.
pub const P41_POWER_LOSS_BLOCKER: &str = POWER_BLOCKED;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn matrix_dimensions_are_56_faults_and_32_threats() {
        assert_eq!(p41_fault_matrix().len(), 56);
        assert_eq!(p41_threat_matrix().len(), 32);
    }

    #[test]
    fn every_fault_diagnostic_is_a_known_gnv_and_unique() {
        let known: BTreeSet<&str> = GNV::ALL.iter().map(|gnv| gnv.code()).collect();
        let mut seen = BTreeSet::new();
        for row in p41_fault_matrix() {
            assert!(
                known.contains(row.expected_diagnostic),
                "unknown {}",
                row.expected_diagnostic
            );
            assert!(!row.test_reference.is_empty() && !row.evidence_level.is_empty());
            assert!(
                seen.insert(row.expected_diagnostic),
                "duplicate {}",
                row.expected_diagnostic
            );
        }
        assert_eq!(seen.len(), 56);
    }

    #[test]
    fn every_threat_row_carries_real_references() {
        for row in p41_threat_matrix() {
            assert!(!row.test_reference.is_empty());
            assert!(!row.oracle_reference.is_empty());
            assert!(!row.diagnostic.is_empty());
        }
    }
}
