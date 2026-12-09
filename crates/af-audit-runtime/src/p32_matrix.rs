//! P32 legacy state ownership matrix (LSV family), 36 fault rows and 24
//! threat rows. Ids are independent from prior phases; every row is
//! deterministic, single-process and in-memory, and all evidence levels are
//! MODEL_VERIFIED. No row claims crash, filesystem, distributed or
//! cryptographic-anchor guarantees.

/// One P32 fault row (16 attributes per spec §10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P32FaultRow {
    /// Stable fault id.
    pub fault_id: &'static str,
    /// The P31 gap being closed.
    pub previous_gap: &'static str,
    /// Release entry exercised.
    pub release_entry: &'static str,
    /// Protected operation category.
    pub operation_category: &'static str,
    /// TEST_ONLY authority source backing the permit.
    pub authority_source: &'static str,
    /// The single controlling state owner.
    pub state_owner: &'static str,
    /// Where the formal publication happens.
    pub publication_point: &'static str,
    /// Deterministic mutation stage.
    pub mutation_stage: &'static str,
    /// Failure mode.
    pub failure_mode: &'static str,
    /// Stable diagnostic the live path emits.
    pub expected_diagnostic: &'static str,
    /// Expected post-attempt state.
    pub expected_state: &'static str,
    /// Recovery verdict.
    pub recovery_verdict: &'static str,
    /// Runtime test reference.
    pub test_reference: &'static str,
    /// Independent oracle reference.
    pub oracle_reference: &'static str,
    /// Evidence level.
    pub evidence_level: &'static str,
    /// Residual risk.
    pub residual_risk: &'static str,
}

/// One P32 threat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P32ThreatRow {
    /// Stable threat id.
    pub threat_id: &'static str,
    /// Attacker capability.
    pub attacker_capability: &'static str,
    /// Forbidden behavior.
    pub forbidden_behavior: &'static str,
    /// Mitigation.
    pub mitigation: &'static str,
    /// Stable diagnostic.
    pub diagnostic: &'static str,
    /// Test reference.
    pub test_reference: &'static str,
    /// Evidence level.
    pub evidence_level: &'static str,
}

const MODEL: &str = "MODEL_VERIFIED";
const AGG: &str = "ProtectedAppendState";
const RESIDUAL: &str = "in-process model only; crash/filesystem/distributed atomicity BLOCKED";

/// The 36 deterministic P32 fault rows.
#[must_use]
pub fn p32_fault_matrix() -> Vec<P32FaultRow> {
    let rows: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
        // LSV-001..012 legacy API / state ownership (LM-01..LM-13 mapping).
        (
            "P32-F01",
            "dual-owner ledger success",
            "consume_and_append",
            "LM-01",
            "LegacyDualOwnerProtectedWriteRejected",
            "LSV-001",
            "release_p31_surface::sp06",
        ),
        (
            "P32-F02",
            "split and republish aggregate",
            "ProtectedAppendState::commit",
            "LM-02",
            "AggregateSplitRepublishRejected",
            "LSV-002",
            "release_runtime_surface",
        ),
        (
            "P32-F03",
            "correction off aggregate",
            "append_correction_authorized",
            "LM-02",
            "LegacyCorrectionOffAggregateRejected",
            "LSV-003",
            "hold_incident_binding",
        ),
        (
            "P32-F04",
            "pre-action off aggregate",
            "pre_action_durable_permitted",
            "LM-03",
            "LegacyPreActionOffAggregateRejected",
            "LSV-004",
            "recorder_gate",
        ),
        (
            "P32-F05",
            "forged migration result",
            "ProtectedAppendState",
            "LM-13",
            "ForgedMigrationResult",
            "LSV-005",
            "release_probe",
        ),
        (
            "P32-F06",
            "protected entry without owner",
            "entry inventory",
            "LM-16",
            "ProtectedEntryWithoutOwner",
            "LSV-006",
            "gate24 inventory",
        ),
        (
            "P32-F07",
            "sequential two-owner substitution",
            "publish_protected_append removed",
            "LM-01",
            "SequentialTwoOwnerSubstitution",
            "LSV-007",
            "shim removal test",
        ),
        (
            "P32-F08",
            "non-aggregate protected append",
            "AuditStream::append_protected",
            "LM-14",
            "NonAggregateProtectedAppend",
            "LSV-008",
            "audit_stream",
        ),
        (
            "P32-F09",
            "external permit index mutation",
            "ledger permit_index",
            "LM-09",
            "ExternalPermitIndexMutation",
            "LSV-009",
            "release_probe #89",
        ),
        (
            "P32-F10",
            "aggregate rebuilt from parts",
            "ProtectedAppendState::new",
            "LM-04",
            "AggregateRebuiltFromParts",
            "LSV-010",
            "release_p31_surface",
        ),
        (
            "P32-F11",
            "post-migration legacy protected use",
            "consume_and_append",
            "LM-01",
            "PostMigrationLegacyProtectedUse",
            "LSV-011",
            "protected_transaction",
        ),
        (
            "P32-F12",
            "single publication boundary",
            "aggregate swap",
            "LM-08",
            "SinglePublicationBoundaryViolation",
            "LSV-012",
            "unwind_boundary",
        ),
        // LSV-013..020 protected fact classification (FC-01..FC-16).
        (
            "P32-F13",
            "unclassifiable fact",
            "classify_fact",
            "FC-07",
            "ProtectedFactUnknownClassification",
            "LSV-013",
            "witness::fc07",
        ),
        (
            "P32-F14",
            "unknown fact witness",
            "issue_test_witness",
            "FC-12",
            "UnknownFactWitnessRejected",
            "LSV-014",
            "witness::fc07",
        ),
        (
            "P32-F15",
            "general fact with protected metadata",
            "issue_test_witness",
            "FC-10",
            "GeneralFactWithProtectedMetadata",
            "LSV-015",
            "witness classification",
        ),
        (
            "P32-F16",
            "protected fact as general",
            "issue_test_witness",
            "FC-11",
            "ProtectedFactMasqueradesGeneral",
            "LSV-016",
            "witness::cf12",
        ),
        (
            "P32-F17",
            "missing protection class field",
            "classify_fact",
            "FC-07",
            "MissingProtectionClass",
            "LSV-017",
            "witness::fc_unknown",
        ),
        (
            "P32-F18",
            "fact/category contradiction",
            "insert_commit_fact_working",
            "FC-08",
            "FactCategoryContradiction",
            "LSV-018",
            "witness classification",
        ),
        (
            "P32-F19",
            "split class commit",
            "CommitAuthorityWorkingSet",
            "FC-09",
            "ProtectionClassSplitCommit",
            "LSV-019",
            "aggregate integrity",
        ),
        (
            "P32-F20",
            "triple metadata loss",
            "simulate_protection_class_loss",
            "FC-07",
            "TripleMetadataLossFailClosed",
            "LSV-020",
            "witness::fc07",
        ),
        // LSV-021..027 panic/unwind (UW-01..UW-03).
        (
            "P32-F21",
            "unwind before swap",
            "candidate clone",
            "UW-02",
            "PrePublicationUnwindModelOnly",
            "LSV-021",
            "unwind_boundary::uw02",
        ),
        (
            "P32-F22",
            "panic confused with abort",
            "fault taxonomy",
            "UW",
            "PanicConfusedWithProcessAbort",
            "LSV-022",
            "unwind_boundary docs",
        ),
        (
            "P32-F23",
            "process abort atomicity claim",
            "out of scope",
            "UW",
            "ProcessAbortAtomicityUnverified",
            "LSV-023",
            "gate24 blocker",
        ),
        (
            "P32-F24",
            "crash durability from unwind",
            "out of scope",
            "UW",
            "RealCrashDurabilityUnverified",
            "LSV-024",
            "gate24 blocker",
        ),
        (
            "P32-F25",
            "post-publication drop panic",
            "no impl Drop audit",
            "UW",
            "PostPublicationDropPanicRisk",
            "LSV-025",
            "drop audit",
        ),
        (
            "P32-F26",
            "uncontrolled unwind fault",
            "deterministic only",
            "UW",
            "UncontrolledUnwindFault",
            "LSV-026",
            "unwind_boundary",
        ),
        (
            "P32-F27",
            "filesystem recovery claim",
            "no backend",
            "UW",
            "FilesystemRecoveryUnverified",
            "LSV-027",
            "durable admission",
        ),
        // LSV-028..033 recovery / idempotency (LM-10..LM-12).
        (
            "P32-F28",
            "ACK lost as not-applied",
            "recover",
            "LM-11",
            "AckLostMisclassified",
            "LSV-028",
            "release_p31_surface::sp10",
        ),
        (
            "P32-F29",
            "UNKNOWN provider auto retry",
            "recovery verdict",
            "LM-12",
            "UnknownProviderAutoRetry",
            "LSV-029",
            "recovery_lineage",
        ),
        (
            "P32-F30",
            "missing recovery index",
            "commit_recovery_view",
            "LM",
            "RecoveryIndexMissing",
            "LSV-030",
            "commit_aggregate",
        ),
        (
            "P32-F31",
            "volatile loss as durable",
            "durability_claim",
            "LM",
            "VolatileLossAsDurable",
            "LSV-031",
            "storage contract",
        ),
        (
            "P32-F32",
            "redelivery second fact",
            "aggregate idempotency",
            "LM-11",
            "RedeliveryCreatedSecondFact",
            "LSV-032",
            "release_p31_surface::sp11",
        ),
        (
            "P32-F33",
            "lineage plane rebuilt",
            "ProtectedAppendState::recover",
            "LM",
            "LineagePlaneSilentlyRebuilt",
            "LSV-033",
            "recovery_lineage",
        ),
        // LSV-034..040 compatibility / durable admission / governance.
        (
            "P32-F34",
            "historical artifact mutation",
            "frozen corpus guard",
            "GOV",
            "HistoricalArtifactMutationRejected",
            "LSV-034",
            "23 gates",
        ),
        (
            "P32-F35",
            "symbol treated as frozen contract",
            "compatibility inventory",
            "GOV",
            "SymbolTreatedAsFrozenContract",
            "LSV-035",
            "P32 compatibility inventory",
        ),
        (
            "P32-F36",
            "runtime case relabel",
            "oracle verification_type",
            "GOV",
            "RuntimeCaseRelabelRejected",
            "LSV-036",
            "gate24 oracle",
        ),
        (
            "P32-F37",
            "api frozen without source",
            "normative audit",
            "GOV",
            "ApiFrozenWithoutNormativeSource",
            "LSV-037",
            "compatibility inventory",
        ),
        (
            "P32-F38",
            "in-memory promoted to durable",
            "durable admission",
            "DUR",
            "InMemoryPromotedToDurableApproval",
            "LSV-038",
            "durable prototype",
        ),
        (
            "P32-F39",
            "backend approved without authorization",
            "durable admission",
            "DUR",
            "DurableBackendApprovedWithoutAuthorization",
            "LSV-039",
            "durable prototype",
        ),
        (
            "P32-F40",
            "release gate opened",
            "approval readiness",
            "GOV",
            "ReleaseReadinessIncorrectlyOpened",
            "LSV-040",
            "approval projection",
        ),
    ];
    rows.iter()
        .map(
            |(
                fault_id,
                previous_gap,
                release_entry,
                mutation_stage,
                failure_mode,
                expected_diagnostic,
                test_reference,
            )| P32FaultRow {
                fault_id,
                previous_gap,
                release_entry,
                operation_category: "AUDIT_BACKFILL/PRE_ACTION/CORRECTION",
                authority_source: "TEST_ONLY registry handle",
                state_owner: AGG,
                publication_point: "single aggregate swap",
                mutation_stage,
                failure_mode,
                expected_diagnostic,
                expected_state: "formal aggregate unchanged on rejection",
                recovery_verdict: "query-only explicit verdict, no re-execution",
                test_reference,
                oracle_reference: "legacy-state-ownership-oracle",
                evidence_level: MODEL,
                residual_risk: RESIDUAL,
            },
        )
        .collect()
}

/// The 24 P32 threat rows.
#[must_use]
pub fn p32_threat_matrix() -> Vec<P32ThreatRow> {
    let rows: &[(&str, &str, &str, &str, &str, &str)] = &[
        (
            "P32-T01",
            "legacy dual-owner success",
            "two independent &mut writeback",
            "aggregate-only protected commit; legacy entry rejects LSV-001",
            "LSV-001",
            "sp06",
        ),
        (
            "P32-T02",
            "compatibility shim bypass",
            "route around the aggregate owner",
            "shim functions deleted; run_protected_append is pub(crate) aggregate-only",
            "LSV-007",
            "source audit",
        ),
        (
            "P32-T03",
            "historical contract conflict",
            "freeze an unsafe Rust signature as normative",
            "four-class constraint audit; no normative public contract found",
            "LSV-035",
            "compatibility inventory",
        ),
        (
            "P32-T04",
            "split publication",
            "observe a half-committed state",
            "one clone + one swap; pre-swap faults zero-mutation",
            "LSV-012",
            "sp02/uw01",
        ),
        (
            "P32-T05",
            "panic before commit",
            "unwind leaves a partial candidate",
            "detached candidate never swapped; formal state unchanged",
            "LSV-021",
            "uw02",
        ),
        (
            "P32-T06",
            "panic after commit",
            "roll back a committed fact",
            "post-swap failures retain the commit; only pre-publication unwind claimed",
            "LSV-021",
            "uw03",
        ),
        (
            "P32-T07",
            "triple metadata loss",
            "reclassify a protected fact as general",
            "authoritative protection class field; UNKNOWN fails closed",
            "LSV-020",
            "fc07",
        ),
        (
            "P32-T08",
            "general misclassification",
            "witness a protected fact via general path",
            "class mismatch rejected PBV-022/LSV-016",
            "LSV-016",
            "witness tests",
        ),
        (
            "P32-T09",
            "unauthorized witness issuance",
            "mint a witness without authority",
            "unified fail-closed guard across all witness entries",
            "PBV-022",
            "cf11/cf12",
        ),
        (
            "P32-T10",
            "commit fact domain corruption",
            "witness with a missing domain",
            "protected class + domain presence enforced",
            "LSV-013",
            "cf02/cf11",
        ),
        (
            "P32-T11",
            "transaction replay",
            "second protected fact for one transaction",
            "transaction_index uniqueness and idempotent redelivery",
            "LSV-032",
            "sp11",
        ),
        (
            "P32-T12",
            "ACK loss",
            "treat an ack-lost commit as not applied",
            "commit retained; recovery is query only",
            "LSV-028",
            "sp10",
        ),
        (
            "P32-T13",
            "volatile state loss",
            "claim durable recovery from memory loss",
            "volatile loss is an explicit lost verdict, not durability",
            "LSV-031",
            "storage tests",
        ),
        (
            "P32-T14",
            "cross-process authority",
            "assume single-process fencing is distributed",
            "in-process claim only; no shared mutable registry",
            "LSV-023",
            "freshness projection",
        ),
        (
            "P32-T15",
            "production durable overclaim",
            "promote an in-memory result",
            "all four durability claims rejected",
            "LSV-038",
            "storage contract",
        ),
        (
            "P32-T16",
            "arbitrary in-process code",
            "construct private aggregate/index types",
            "96+ compile probes enforce visibility",
            "LSV-009",
            "release probes",
        ),
        (
            "P32-T17",
            "recorder plane conflation",
            "infer admission from an audit commit",
            "distinct recorder planes; action count moves only on full path",
            "LSV-006",
            "recorder_gate",
        ),
        (
            "P32-T18",
            "correction binding weakening",
            "skip P28/P29 operation binding",
            "correction reuses the aggregate full-binding validation",
            "LSV-003",
            "repair_retention",
        ),
        (
            "P32-T19",
            "repair split ownership",
            "split RepairTransactionLedger",
            "repair keeps its single clone-and-swap ledger",
            "LSV-012",
            "repair_transaction tests",
        ),
        (
            "P32-T20",
            "stale authority across source",
            "present a foreign registry revision",
            "final fence compares the sealed verdict incl. source identity",
            "TIV-017",
            "authority_revision",
        ),
        (
            "P32-T21",
            "oracle provenance tamper",
            "replace generator or add GOLDEN_FROZEN",
            "gate rejects corpus with LSV-040",
            "LSV-040",
            "gate24 tamper tests",
        ),
        (
            "P32-T22",
            "verification-type relabel",
            "rename a structural case to runtime",
            "per-case RUNTIME/STRUCTURAL label asserted in corpus",
            "LSV-036",
            "gate24 oracle",
        ),
        (
            "P32-T23",
            "read-only evidence re-authorization",
            "gain new authority from historical reads",
            "historical evidence stays read-only, no new grant",
            "LSV-034",
            "historical inventory",
        ),
        (
            "P32-T24",
            "test-only elevation",
            "mint a production witness",
            "production_durable_witness always PBV-013",
            "LSV-038",
            "commit_witness",
        ),
    ];
    rows.iter()
        .map(
            |(
                threat_id,
                attacker_capability,
                forbidden_behavior,
                mitigation,
                diagnostic,
                test_reference,
            )| {
                P32ThreatRow {
                    threat_id,
                    attacker_capability,
                    forbidden_behavior,
                    mitigation,
                    diagnostic,
                    test_reference,
                    evidence_level: MODEL,
                }
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsv::LegacyStateViolation;

    #[test]
    fn matrix_dimensions_and_uniqueness() {
        // 40 fault rows cover the full LSV-001..040 vocabulary (the spec's
        // nominal F01..F36 range is expanded to one row per LSV code); 24
        // threat rows cover spec §10's threat model.
        let faults = p32_fault_matrix();
        let threats = p32_threat_matrix();
        assert_eq!(faults.len(), 40);
        assert_eq!(threats.len(), 24);
        let unique: std::collections::BTreeSet<_> = faults.iter().map(|row| row.fault_id).collect();
        assert_eq!(unique.len(), faults.len());
        let unique_threats: std::collections::BTreeSet<_> =
            threats.iter().map(|row| row.threat_id).collect();
        assert_eq!(unique_threats.len(), threats.len());
        assert!(
            faults
                .iter()
                .all(|row| row.evidence_level == "MODEL_VERIFIED")
        );
        assert!(
            threats
                .iter()
                .all(|row| row.evidence_level == "MODEL_VERIFIED")
        );
    }

    #[test]
    fn lsv_family_spans_001_to_040() {
        assert_eq!(
            LegacyStateViolation::LegacyDualOwnerProtectedWriteRejected.code(),
            "LSV-001"
        );
        assert_eq!(
            LegacyStateViolation::ReleaseReadinessIncorrectlyOpened.code(),
            "LSV-040"
        );
    }
}
