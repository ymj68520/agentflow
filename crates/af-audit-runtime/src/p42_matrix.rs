//! P42 genesis handoff continuity matrix: 56 fault rows and 32 threat rows
//! (AF-PHASE-P42-EXECUTION@1 §14).
//!
//! Every fault row maps 1:1 to a GHV diagnostic and names the executing test
//! that reaches the condition, the independent oracle group that checks it,
//! the evidence level and any residual blocker. A first protected commit on a
//! new store exists only through the sealed
//! [`crate::durable::genesis::VerifiedGenesisHandoff`]; the generation-1 genesis
//! proof is a non-reclaimable retention root and replay reads that root rather
//! than the moving business head. Governance rows remain non-claims: hostile
//! same-UID protection, production authority, power-loss durability and
//! release readiness stay blocked or unverified.

use crate::ghv::GenesisHandoffViolation as GHV;

// Evidence level vocabulary (§21.3).
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const IN_MEMORY: &str = "IN_MEMORY_RUNTIME_VERIFIED";
const FIRST_COMMIT: &str = "LOCAL_FIRST_COMMIT_AUTHORITY_VERIFIED";
const HANDOFF: &str = "LOCAL_GENESIS_HANDOFF_VERIFIED";
const LINEAGE: &str = "LOCAL_GENESIS_LINEAGE_PRESERVED";
const GC_SAFE: &str = "LOCAL_GC_SAFE_GENESIS_REPLAY_VERIFIED";
const PARTIAL: &str = "LOCAL_PARTIAL_GENESIS_RESOLUTION_VERIFIED";
const CROSS_PROCESS: &str = "LOCAL_CROSS_PROCESS_HANDOFF_OBSERVED";
const POWER_BLOCKED: &str = "POWER_LOSS_DURABILITY_UNVERIFIED";
const HOSTILE_BLOCKED: &str = "HOSTILE_SAME_UID_PROTECTION_UNVERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_UID: &str = "same-UID hostile process needs OS mandatory access control";
const POWER: &str = "real power-loss/host-crash durability remains UNVERIFIED";
const PROD: &str = "local handoff continuity is not production durable commit or authority";

// Oracle groups (§16.1, ten groups summing to 232).
const A_FIRST_COMMIT: &str = "A-first-commit-reachability";
const B_LEGACY: &str = "B-legacy-admission";
const C_HANDOFF: &str = "C-genesis-handoff";
const D_LINEAGE: &str = "D-genesis-lineage";
const E_GC: &str = "E-gc-retention";
const F_PARTIAL: &str = "F-partial-genesis-resolution";
const G_REPLAY: &str = "G-replay-ack";
const H_CROSS: &str = "H-cross-process-e2e";
const I_COMPAT: &str = "I-compatibility-capacity";
const J_GOV: &str = "J-governance";

/// One P42 fault row (§14.1, 17 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P42FaultRow {
    pub fault_id: String,
    pub entry_symbol: &'static str,
    pub authority_source: &'static str,
    pub genesis_identity: &'static str,
    pub store_identity: &'static str,
    pub transaction_identity: &'static str,
    pub generation: &'static str,
    pub genesis_proof_location: &'static str,
    pub lock_identity: &'static str,
    pub reclamation_state: &'static str,
    pub partial_genesis_phase: &'static str,
    pub ack_state: &'static str,
    pub expected_diagnostic: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P42 threat row (§14.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P42ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// Per-GHV execution metadata: (test, oracle group, evidence level, blocker).
#[allow(clippy::match_same_arms)]
fn metadata(ghv: GHV) -> (&'static str, &'static str, &'static str, &'static str) {
    match ghv {
        // GHV-001..008 first commit / legacy bypass.
        GHV::LegacyV1AdmitFirstCommitWithoutGenesis => (
            "gap01/ho_legacy_v1",
            A_FIRST_COMMIT,
            FIRST_COMMIT,
            NO_BLOCKER,
        ),
        GHV::LegacyV0AdmitFirstCommitWithoutGenesis => {
            ("gap02", A_FIRST_COMMIT, FIRST_COMMIT, NO_BLOCKER)
        }
        GHV::FirstCommitCapabilityRequiresHandoff => {
            ("ho04/probe-220", A_FIRST_COMMIT, STRUCTURAL, NO_BLOCKER)
        }
        GHV::LegacySandboxAdmissionNotGenesisAuthority => {
            ("gap01", B_LEGACY, FIRST_COMMIT, NO_BLOCKER)
        }
        GHV::WriterGuardCreatesLockForIncompleteStore => {
            ("gap03", A_FIRST_COMMIT, STRUCTURAL, NO_BLOCKER)
        }
        GHV::UnauthorizedFirstProtectedCommitRejected => (
            "ho_observation/ho15",
            A_FIRST_COMMIT,
            FIRST_COMMIT,
            NO_BLOCKER,
        ),
        GHV::VerifiedHandoffForged => ("probe-217", C_HANDOFF, STRUCTURAL, NO_BLOCKER),
        GHV::ObservationCannotConstructHandoff => {
            ("ho_observation", C_HANDOFF, STRUCTURAL, NO_BLOCKER)
        }
        // GHV-009..016 handoff / identity.
        GHV::HandoffGenesisIdentityMismatch => ("ho15", C_HANDOFF, HANDOFF, NO_BLOCKER),
        GHV::HandoffStoreIdentityMismatch => ("ho06", C_HANDOFF, HANDOFF, NO_BLOCKER),
        GHV::HandoffLockIdentityMismatch => ("ho06/gl12", C_HANDOFF, HANDOFF, NO_BLOCKER),
        GHV::HandoffGenesisProofMissing => ("ho_observation", D_LINEAGE, LINEAGE, NO_BLOCKER),
        GHV::HandoffGenesisProofNotV1 => ("gap02/gl16", D_LINEAGE, LINEAGE, NO_BLOCKER),
        GHV::HandoffHeadLineageBroken => ("ho_lineage_chain", D_LINEAGE, LINEAGE, NO_BLOCKER),
        GHV::HandoffRequestIdentityMismatch => {
            ("ho15/xp_wrong/gl10", C_HANDOFF, HANDOFF, NO_BLOCKER)
        }
        GHV::StaleBootstrapHandleOverwriteRejected => ("ho09", C_HANDOFF, HANDOFF, NO_BLOCKER),
        // GHV-017..024 lineage / retention root.
        GHV::GenesisProofAbsentFromRetentionRoot => ("gl03", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::GenesisGenerationReclamationProposed => ("gl04", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::GenesisLineageNotCarriedToHead => ("ho05/gl12", D_LINEAGE, LINEAGE, NO_BLOCKER),
        GHV::OrdinaryCommitMintedSecondGenesis => ("ho05", D_LINEAGE, FIRST_COMMIT, NO_BLOCKER),
        GHV::StoreIdentityRegeneratedAtHandoff => ("gap05/ho06", C_HANDOFF, HANDOFF, NO_BLOCKER),
        GHV::GenesisIdentityLostAfterTransaction => ("ho08/rc02", D_LINEAGE, LINEAGE, NO_BLOCKER),
        GHV::LineageFormatExtensionRequiresApproval => (
            "lineage-storage-decision",
            D_LINEAGE,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        GHV::GenesisProofLocationUnverifiable => ("gl16", D_LINEAGE, LINEAGE, NO_BLOCKER),
        // GHV-025..032 GC / replay continuity.
        GHV::GenesisOnlyProofReclamationRejected => ("gap06/gl04", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::GenesisReplayUnverifiableAfterGc => ("gl07", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::GenesisReplayBoundToMovingHead => ("gl07", G_REPLAY, GC_SAFE, NO_BLOCKER),
        GHV::StaleReclamationPlanRejected => ("gl15", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::GenesisUnlinkDoubleCheckFailed => ("gl04/gap06", E_GC, GC_SAFE, NO_BLOCKER),
        GHV::TransactionReplayDuplicateFact => ("ho09/gl11", G_REPLAY, IN_MEMORY, NO_BLOCKER),
        GHV::GenesisReplayReconsumedPermit => ("rc03", G_REPLAY, GC_SAFE, NO_BLOCKER),
        GHV::CorruptedGenesisHistoryBlocksReclamation => ("gl16", E_GC, GC_SAFE, NO_BLOCKER),
        // GHV-033..040 partial genesis resolution.
        GHV::PartialGenesisInferredFresh => ("pg16", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeIdentityInsufficient => ("pg01/pg02", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeWrongOwner => ("pg14", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeDifferentRequest => ("pg11", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeLockObjectReplaced => ("pg13", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeCandidateConflict => ("pg03/pg04/pg05", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialHistoryUnknownRecoveryRequired => ("pg06/pg15", F_PARTIAL, PARTIAL, NO_BLOCKER),
        GHV::PartialResumeMaterialCorrupted => ("pg12", F_PARTIAL, PARTIAL, NO_BLOCKER),
        // GHV-041..046 ACK / receipt / cross-process.
        GHV::GenesisReceiptNotCommitReceipt => ("gap08", G_REPLAY, IN_MEMORY, NO_BLOCKER),
        GHV::CommitReceiptNotGenesisReceipt => ("gap08", G_REPLAY, IN_MEMORY, NO_BLOCKER),
        GHV::GenesisAckDoesNotImplyTransactionApplied => ("rc01", G_REPLAY, IN_MEMORY, NO_BLOCKER),
        GHV::AckUnknownCausedDuplicateGenesis => ("rc06/pg09", G_REPLAY, PARTIAL, NO_BLOCKER),
        GHV::CrossProcessHandoffIdentityDrift => ("xp_abcd", H_CROSS, CROSS_PROCESS, NO_BLOCKER),
        GHV::CrossProcessGenesisNotReverified => ("xp_abcd", H_CROSS, CROSS_PROCESS, NO_BLOCKER),
        // GHV-047..052 sandbox / compatibility.
        GHV::HandoffSandboxAdmissionNotApproved => ("sc-handoff", I_COMPAT, STRUCTURAL, NO_BLOCKER),
        GHV::HandoffPathTraversalRejected => ("sc-handoff", I_COMPAT, STRUCTURAL, NO_BLOCKER),
        GHV::HandoffSymlinkEscapeRejected => ("sc-handoff", I_COMPAT, STRUCTURAL, NO_BLOCKER),
        GHV::LegacyV0ImplicitMigrationRejected => ("gap02", I_COMPAT, STRUCTURAL, NO_BLOCKER),
        GHV::LegacyV1ImplicitGenesisMigrationRejected => {
            ("ho_legacy_v1", I_COMPAT, FIRST_COMMIT, NO_BLOCKER)
        }
        GHV::HandoffSandboxBudgetExceeded => ("sc-budget", I_COMPAT, STRUCTURAL, NO_BLOCKER),
        // GHV-053..056 governance / overclaim.
        GHV::LocalHandoffNotProductionDurableCommit => ("probe-228", J_GOV, STRUCTURAL, PROD),
        GHV::LocalContinuityNotProductionAuthority => ("probe-227", J_GOV, STRUCTURAL, PROD),
        GHV::PowerLossContinuityOverclaim => ("governance", J_GOV, STRUCTURAL, POWER),
        GHV::HostileSameUidHandoffOverclaim => {
            ("governance/probe-228", J_GOV, STRUCTURAL, HOSTILE_UID)
        }
    }
}

/// Group-level static profile for the descriptive matrix fields.
#[allow(clippy::match_same_arms)]
fn profile(
    ghv: GHV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    let proof = "generations/gen-1.snap";
    match ghv.code() {
        // (entry, authority, genesis_id, store_id, tx_id, generation, reclaim, phase, ack)
        code if code.starts_with("GHV-00") => (
            "LocalDurableTransactionStore::admit",
            "legacy-sandbox-admission",
            "none",
            "p42-store",
            "business-tx-identity",
            "gen-1",
            "not-applicable",
            "fresh-or-legacy",
            "no-genesis-ack",
        ),
        code if code.starts_with("GHV-01") => (
            "verify_genesis_handoff",
            "verified-genesis-handoff",
            "genesis-identity",
            "p42-store",
            "genesis-request-identity",
            "gen-1..N",
            "proof-retained",
            "verified-lineage",
            "genesis-ack-returned",
        ),
        code if code.starts_with("GHV-02") => (
            "guard_plan_for_genesis",
            "verified-genesis-handoff",
            "genesis-identity",
            "p42-store",
            "business-tx-identity",
            "gen-1-root",
            proof,
            "retention-protected",
            "maintenance-ack",
        ),
        code if code.starts_with("GHV-03") => (
            "classify_partial_resolution",
            "evidence-driven-resolution",
            "genesis-identity",
            "p42-store",
            "genesis-request-identity",
            "gen-1",
            "no-unlink",
            "partial-phase",
            "ack-unknown-allowed",
        ),
        code if code.starts_with("GHV-04") => (
            "commit_first_ordinary_transaction",
            "verified-genesis-handoff",
            "genesis-identity",
            "p42-store",
            "business-tx-identity",
            "gen-2..N",
            "proof-retained",
            "live-runtime",
            "separate-ack-domains",
        ),
        code if code.starts_with("GHV-05") => (
            "verify_genesis_handoff",
            "sandbox-containment",
            "genesis-identity",
            "p42-store",
            "genesis-request-identity",
            "gen-1..N",
            "proof-retained",
            "compatibility-boundary",
            "genesis-ack-returned",
        ),
        _ => (
            "governance",
            "local-only",
            "genesis-identity",
            "p42-store",
            "business-tx-identity",
            "gen-1..N",
            "writer.lock(dev,inode)",
            "governance",
            "release-blocked",
        ),
    }
}

/// Builds the 56 fault rows, one per GHV in protocol order.
#[must_use]
pub fn p42_fault_matrix() -> Vec<P42FaultRow> {
    GHV::ALL
        .iter()
        .enumerate()
        .map(|(index, ghv)| {
            let (actual_test, oracle_reference, evidence_level, remaining_blocker) = metadata(*ghv);
            let (
                entry_symbol,
                authority_source,
                genesis_identity,
                store_identity,
                transaction_identity,
                generation,
                reclamation_state,
                partial_genesis_phase,
                ack_state,
            ) = profile(*ghv);
            P42FaultRow {
                fault_id: format!("P42-F{:02}", index + 1),
                entry_symbol,
                authority_source,
                genesis_identity,
                store_identity,
                transaction_identity,
                generation,
                genesis_proof_location: genesis_proof_relative(),
                lock_identity: lock_identity(),
                reclamation_state,
                partial_genesis_phase,
                ack_state,
                expected_diagnostic: ghv.code(),
                actual_test,
                oracle_reference,
                evidence_level,
                remaining_blocker,
            }
        })
        .collect()
}

fn genesis_proof_relative() -> &'static str {
    "generations/gen-1.snap"
}

fn lock_identity() -> &'static str {
    "writer.lock(dev,inode)"
}

/// The 32 named threats (§14.2), each with a reachable diagnostic and test.
#[must_use]
pub fn p42_threat_matrix() -> Vec<P42ThreatRow> {
    let rows: [(&str, &str, GHV, &str, &str, &str, &str); 32] = [
        (
            "Legacy admit first-commit bypass (V1)",
            "LocalDurableTransactionStore::admit reaches gen-1 with no genesis",
            GHV::LegacyV1AdmitFirstCommitWithoutGenesis,
            "gap01",
            A_FIRST_COMMIT,
            FIRST_COMMIT,
            NO_BLOCKER,
        ),
        (
            "Legacy admit first-commit bypass (V0)",
            "LocalFileTransactionStorePrototype::admit reaches V0 gen-1",
            GHV::LegacyV0AdmitFirstCommitWithoutGenesis,
            "gap02",
            A_FIRST_COMMIT,
            FIRST_COMMIT,
            NO_BLOCKER,
        ),
        (
            "Forged first-commit capability",
            "a handoff token built outside the sealed gate",
            GHV::VerifiedHandoffForged,
            "probe-217",
            C_HANDOFF,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Observation promoted to handoff authority",
            "an empty/prepared verdict used to construct a handoff",
            GHV::ObservationCannotConstructHandoff,
            "ho_observation",
            C_HANDOFF,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Writer guard lock on incomplete store",
            "create(true) lock for a namespace with no genesis",
            GHV::WriterGuardCreatesLockForIncompleteStore,
            "gap03",
            A_FIRST_COMMIT,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Genesis identity drift at handoff",
            "presented genesis identity differs from the gen-1 proof",
            GHV::HandoffGenesisIdentityMismatch,
            "ho15",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Store identity drift at handoff",
            "the live store is bound to a different store identity",
            GHV::HandoffStoreIdentityMismatch,
            "ho06",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Lock domain split across handoff",
            "bootstrap and lineage observe different lock inodes",
            GHV::HandoffLockIdentityMismatch,
            "ho06",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Missing genesis proof",
            "generation-1 snapshot absent on reopen",
            GHV::HandoffGenesisProofMissing,
            "ho_observation",
            D_LINEAGE,
            LINEAGE,
            NO_BLOCKER,
        ),
        (
            "Non-V1 genesis proof",
            "a V0/legacy frame presented as the genesis generation",
            GHV::HandoffGenesisProofNotV1,
            "gap02",
            D_LINEAGE,
            LINEAGE,
            NO_BLOCKER,
        ),
        (
            "Broken head lineage",
            "previous-generation links do not reach generation 1",
            GHV::HandoffHeadLineageBroken,
            "ho_lineage_chain",
            D_LINEAGE,
            LINEAGE,
            NO_BLOCKER,
        ),
        (
            "Wrong genesis request on committed store",
            "a different request identity targets an existing genesis",
            GHV::HandoffRequestIdentityMismatch,
            "ho15",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Stale bootstrap overwrite",
            "an old handle commits against an advanced head",
            GHV::StaleBootstrapHandleOverwriteRejected,
            "ho09",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Genesis proof outside retention roots",
            "gen-1 missing from the required retention set",
            GHV::GenesisProofAbsentFromRetentionRoot,
            "gl03",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Plan proposes genesis reclamation",
            "a P37 plan names the gen-1 proof for removal",
            GHV::GenesisGenerationReclamationProposed,
            "gl04",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Lineage lost at the new head",
            "an ordinary commit drops the genesis binding",
            GHV::GenesisLineageNotCarriedToHead,
            "ho05",
            D_LINEAGE,
            LINEAGE,
            NO_BLOCKER,
        ),
        (
            "Second genesis from an ordinary commit",
            "a business transaction reuses the genesis identity slot",
            GHV::OrdinaryCommitMintedSecondGenesis,
            "ho05",
            D_LINEAGE,
            FIRST_COMMIT,
            NO_BLOCKER,
        ),
        (
            "Store identity regenerated",
            "the handoff rebuilds rather than reuses the store identity",
            GHV::StoreIdentityRegeneratedAtHandoff,
            "gap05",
            C_HANDOFF,
            HANDOFF,
            NO_BLOCKER,
        ),
        (
            "Genesis identity lost after transactions",
            "the genesis no longer verifies after ordinary commits",
            GHV::GenesisIdentityLostAfterTransaction,
            "ho08",
            D_LINEAGE,
            LINEAGE,
            NO_BLOCKER,
        ),
        (
            "Unauthorized frozen-format extension",
            "carrying lineage in every snapshot would change V1 bytes",
            GHV::LineageFormatExtensionRequiresApproval,
            "lineage-storage-decision",
            D_LINEAGE,
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Unique genesis proof unlink",
            "the unlink double check is asked to remove gen-1",
            GHV::GenesisOnlyProofReclamationRejected,
            "gl04",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Genesis unverifiable after GC",
            "replay fails once historical generations are reclaimed",
            GHV::GenesisReplayUnverifiableAfterGc,
            "gl07",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Replay bound to moving head",
            "genesis replay reads the business head instead of gen-1",
            GHV::GenesisReplayBoundToMovingHead,
            "gl07",
            G_REPLAY,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Stale reclamation plan",
            "a plan executes after the head advanced",
            GHV::StaleReclamationPlanRejected,
            "gl15",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Duplicate business fact on replay",
            "replaying a transaction appends a second protected fact",
            GHV::TransactionReplayDuplicateFact,
            "ho09",
            G_REPLAY,
            IN_MEMORY,
            NO_BLOCKER,
        ),
        (
            "Genesis replay consumes a permit",
            "idempotent genesis confirmation touches the permit ledger",
            GHV::GenesisReplayReconsumedPermit,
            "rc03",
            G_REPLAY,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Corrupted genesis history reclaimed",
            "damaged gen-1 becomes eligible for removal",
            GHV::CorruptedGenesisHistoryBlocksReclamation,
            "gl16",
            E_GC,
            GC_SAFE,
            NO_BLOCKER,
        ),
        (
            "Partial genesis treated as fresh",
            "a partial namespace is reinitialized as empty",
            GHV::PartialGenesisInferredFresh,
            "pg16",
            F_PARTIAL,
            PARTIAL,
            NO_BLOCKER,
        ),
        (
            "Wrong-owner resume",
            "a foreign owner attempts forward resolution",
            GHV::PartialResumeWrongOwner,
            "pg14",
            F_PARTIAL,
            PARTIAL,
            NO_BLOCKER,
        ),
        (
            "Different-request partial takeover",
            "a different request resumes an in-flight genesis",
            GHV::PartialResumeDifferentRequest,
            "pg11",
            F_PARTIAL,
            PARTIAL,
            NO_BLOCKER,
        ),
        (
            "Local continuity overclaimed as power-loss proof",
            "local ordering presented as host-crash durability",
            GHV::PowerLossContinuityOverclaim,
            "governance",
            J_GOV,
            POWER_BLOCKED,
            POWER,
        ),
        (
            "Cooperative continuity overclaimed as hostile isolation",
            "advisory flock presented as same-UID hostile protection",
            GHV::HostileSameUidHandoffOverclaim,
            "governance",
            J_GOV,
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
    ];
    rows.iter()
        .enumerate()
        .map(
            |(
                index,
                (
                    threat,
                    description,
                    diagnostic,
                    test_reference,
                    oracle_reference,
                    evidence,
                    blocker,
                ),
            )| {
                let _ = description;
                P42ThreatRow {
                    threat_id: format!("P42-T{:02}", index + 1),
                    threat,
                    diagnostic: diagnostic.code(),
                    test_reference,
                    oracle_reference,
                    evidence_level: evidence,
                    remaining_blocker: blocker,
                }
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_matrix_has_one_row_per_ghv_with_known_diagnostics() {
        let faults = p42_fault_matrix();
        assert_eq!(faults.len(), 56);
        let known: std::collections::BTreeSet<&str> =
            GHV::ALL.iter().map(|ghv| ghv.code()).collect();
        for (index, row) in faults.iter().enumerate() {
            assert_eq!(row.fault_id, format!("P42-F{:02}", index + 1));
            assert!(known.contains(row.expected_diagnostic));
            assert!(!row.actual_test.is_empty());
            assert!(!row.evidence_level.is_empty());
            assert!(!row.genesis_proof_location.is_empty());
        }
        let diagnostics: std::collections::BTreeSet<&str> =
            faults.iter().map(|row| row.expected_diagnostic).collect();
        assert_eq!(diagnostics.len(), 56, "fault diagnostics must be unique");
    }

    #[test]
    fn threat_matrix_has_32_referenced_rows() {
        let threats = p42_threat_matrix();
        assert_eq!(threats.len(), 32);
        let known: std::collections::BTreeSet<&str> =
            GHV::ALL.iter().map(|ghv| ghv.code()).collect();
        for (index, row) in threats.iter().enumerate() {
            assert_eq!(row.threat_id, format!("P42-T{:02}", index + 1));
            assert!(known.contains(row.diagnostic));
            assert!(!row.test_reference.is_empty());
            assert!(!row.remaining_blocker.is_empty());
        }
    }

    #[test]
    fn governance_rows_keep_claim_caps_blocked() {
        let threats = p42_threat_matrix();
        assert!(
            threats
                .iter()
                .any(|row| row.evidence_level == POWER_BLOCKED)
        );
        assert!(
            threats
                .iter()
                .any(|row| row.evidence_level == HOSTILE_BLOCKED)
        );
    }
}
