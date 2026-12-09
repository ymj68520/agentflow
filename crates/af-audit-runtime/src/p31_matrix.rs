//! P31 release-reachable transaction closure — fault and threat matrices.
//!
//! Ids are independent from the P18-P30 vocabularies; every fault is
//! deterministic, single-process and in-memory. The diagnostic column names
//! the code the live Rust path actually emits: the aggregate append driver
//! uses the frozen TIV structural family and PCV binding rejections, the
//! unified witness guard emits PBV-022, the final-commit freshness fence
//! maps onto TIV-017, and durability overclaim keeps its FTV code. The new
//! P31 LIV family is the validator vocabulary that names the same
//! linearization conditions and is cross-referenced per row. All evidence is
//! MODEL_VERIFIED; durable and cross-process claims remain blocked.
//!
//! Scope note (P31 §8.2): the model proves `Result::Err` atomicity through one
//! aggregate swap. Panic/unwind, crash, filesystem and distributed atomicity
//! are explicitly UNVERIFIED — no `Drop`, `catch_unwind` or crash fence
//! exists, and no row claims otherwise.

const MODEL: &str = "MODEL_VERIFIED";
const TEST_ONLY: &str = "TEST_ONLY sealed CurrentAuthorityRevision";

/// One P31 fault row (the 15 attributes of P31 §12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P31FaultRow {
    /// Stable fault id.
    pub fault_id: &'static str,
    /// Precondition for the attempt.
    pub preconditions: &'static str,
    /// Release-reachable entry surface under test.
    pub release_entry: &'static str,
    /// The single state owner that must publish the outcome.
    pub state_owner: &'static str,
    /// Authority source backing the legitimate path.
    pub authority_source: &'static str,
    /// Transaction identity under test.
    pub transaction_identity: &'static str,
    /// The single commit boundary.
    pub commit_boundary: &'static str,
    /// Deterministic mutation/fault stage.
    pub mutation_stage: &'static str,
    /// Transition that must never occur.
    pub forbidden_transition: &'static str,
    /// Stable diagnostic the live path emits.
    pub expected_diagnostic: &'static str,
    /// Facts still committed after the attempt.
    pub resulting_fact_set: &'static str,
    /// Recovery classification.
    pub recovery_verdict: &'static str,
    /// Runtime test reference.
    pub test_reference: &'static str,
    /// Independent oracle reference.
    pub oracle_reference: &'static str,
    /// Evidence level.
    pub evidence_level: &'static str,
}

/// One P31 threat row (7 attributes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P31ThreatRow {
    /// Stable threat id.
    pub threat_id: &'static str,
    /// Entry surface attacked.
    pub entry_surface: &'static str,
    /// Attacker capability.
    pub attacker_capability: &'static str,
    /// Forbidden behavior.
    pub forbidden_behavior: &'static str,
    /// Mitigation in place.
    pub mitigation: &'static str,
    /// Stable diagnostic when the mitigation fires.
    pub diagnostic: &'static str,
    /// Evidence level.
    pub evidence_level: &'static str,
}

#[allow(clippy::too_many_arguments)]
fn fault(
    fault_id: &'static str,
    preconditions: &'static str,
    release_entry: &'static str,
    state_owner: &'static str,
    transaction_identity: &'static str,
    commit_boundary: &'static str,
    mutation_stage: &'static str,
    forbidden_transition: &'static str,
    expected_diagnostic: &'static str,
    resulting_fact_set: &'static str,
    recovery_verdict: &'static str,
    test_reference: &'static str,
    oracle_reference: &'static str,
) -> P31FaultRow {
    P31FaultRow {
        fault_id,
        preconditions,
        release_entry,
        state_owner,
        authority_source: TEST_ONLY,
        transaction_identity,
        commit_boundary,
        mutation_stage,
        forbidden_transition,
        expected_diagnostic,
        resulting_fact_set,
        recovery_verdict,
        test_reference,
        oracle_reference,
        evidence_level: MODEL,
    }
}

fn threat(
    threat_id: &'static str,
    entry_surface: &'static str,
    attacker_capability: &'static str,
    forbidden_behavior: &'static str,
    mitigation: &'static str,
    diagnostic: &'static str,
) -> P31ThreatRow {
    P31ThreatRow {
        threat_id,
        entry_surface,
        attacker_capability,
        forbidden_behavior,
        mitigation,
        diagnostic,
        evidence_level: MODEL,
    }
}

/// The 32 deterministic P31 fault rows.
#[must_use]
pub fn p31_fault_matrix() -> Vec<P31FaultRow> {
    let swap = "one ProtectedAppendState swap";
    vec![
        // F01..F08: single publication / state ownership.
        fault(
            "P31-F01",
            "valid permit before any candidate",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "BEFORE_VALIDATE",
            "request validation bypass",
            "TIV-003",
            "0 records, 0 consumptions",
            "OUTCOME_UNKNOWN",
            "release_p31_surface::sp02_to_sp05_every_pre_publication_fault_is_a_no_mutation_failure",
            "release-transaction-authority B01",
        ),
        fault(
            "P31-F02",
            "request shape valid",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "AFTER_AUTHORITY_RESOLVE",
            "unresolved domain reaches verification",
            "TIV-003",
            "0 records, 0 consumptions",
            "re-resolve handle, never self-attest",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority B02",
        ),
        fault(
            "P31-F03",
            "domain resolved",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "VERIFY_PERMIT",
            "binding failure reaches candidate stage",
            "TIV-003 / PCV-013..020",
            "0 records, 0 consumptions",
            "fix binding and redeliver",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority B03",
        ),
        fault(
            "P31-F04",
            "all checks passed",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "AFTER_CANDIDATE_PREPARE",
            "formal aggregate mutated before publication",
            "TIV-004",
            "0 records, 0 consumptions",
            "candidate discarded; aggregate unchanged",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority B04",
        ),
        fault(
            "P31-F05",
            "aggregate candidate cloned",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "AFTER_CANDIDATE_CONSUMPTION",
            "consumption observable without append",
            "TIV-004",
            "0 records, 0 consumptions",
            "no half transaction",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority C01",
        ),
        fault(
            "P31-F06",
            "consumption staged on candidate",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "AFTER_CANDIDATE_APPEND",
            "append observable without consumption index",
            "TIV-005 / PCV-020",
            "0 records, 0 consumptions",
            "refresh head and redeliver idempotently",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority C02",
        ),
        fault(
            "P31-F07",
            "candidate record and consumption present",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "AFTER_CANDIDATE_INDEX",
            "index update lands without the rest of the aggregate",
            "TIV-002",
            "0 records, 0 consumptions",
            "candidate dropped before swap",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority C03",
        ),
        fault(
            "P31-F08",
            "complete candidate validated",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "BEFORE_PUBLICATION",
            "two independent formal-state publications",
            "TIV-004 / LIV-003",
            "0 records, 0 consumptions",
            "single swap rejected; formal state unchanged",
            "release_p31_surface::sp02_to_sp05",
            "release-transaction-authority B05",
        ),
        // F09..F15: witness entry / capability domain.
        fault(
            "P31-F09",
            "protected fact recorded in protected_index",
            "TestCommitAuthority::issue_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "working-set swap already committed",
            "legacy issuer reached for protected fact",
            "legacy witness bypasses domain guard",
            "PBV-022 / LIV-009",
            "no new witness, no admission",
            "use guarded protected issuer",
            "witness::cf11_legacy_witness_guard_rejects_domainless_protected_fact",
            "release-transaction-authority D01",
        ),
        fault(
            "P31-F10",
            "domain entry removed after commit",
            "issue_protected_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "read-only issuance",
            "fact without domain witnessed",
            "domainless protected fact witnessed",
            "TIV-013 / LIV-010",
            "no new witness",
            "RECOVERY_REQUIRED",
            "witness::cf02_cf11_missing_domain_is_tiv009_and_blocks_witness_tiv013",
            "release-transaction-authority D02",
        ),
        fault(
            "P31-F11",
            "protected index references a generation",
            "issue_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "read-only issuance",
            "index points at missing/different fact",
            "foreign fact witnessed",
            "TIV-012 / LIV-011",
            "no new witness",
            "RECOVERY_REQUIRED",
            "witness::cf03_missing_protected_index_is_tiv010",
            "release-transaction-authority D03",
        ),
        fault(
            "P31-F12",
            "witness request binding supplied",
            "issue_bound_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "read-only issuance",
            "incomplete binding accepted",
            "witness with incomplete binding",
            "MGV-007 / LIV-012",
            "no new witness",
            "reject and redeliver full binding",
            "mandatory_gate::post_commit_rebinding",
            "release-transaction-authority D04",
        ),
        fault(
            "P31-F13",
            "fact committed under transaction A",
            "issue_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-A",
            "read-only issuance",
            "witness reused under transaction B",
            "cross-transaction witness",
            "PBV-022 / LIV-013",
            "no new witness",
            "CONFLICT",
            "witness::cf11_legacy_witness_guard_rejects_domainless_protected_fact",
            "release-transaction-authority D05",
        ),
        fault(
            "P31-F14",
            "fact committed for action A",
            "issue_bound_test_witness",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "read-only issuance",
            "same fact backs another action",
            "cross-action witness",
            "MGV-007 / LIV-013",
            "no new witness",
            "reject mismatched action",
            "commitment_enforcement::bound_witness_action_guard",
            "release-transaction-authority D06",
        ),
        fault(
            "P31-F15",
            "TEST_ONLY witness in hand",
            "verify_witness (Production env)",
            "CommitAuthorityWorkingSet",
            "witness-tx-1",
            "gate evaluation",
            "test witness passes production gate",
            "test-only evidence elevated",
            "PBV-013 / LIV-014",
            "no production admission",
            "production stays blocked",
            "commit_witness::b27_test_witness_fails_production_gate",
            "release-transaction-authority D07",
        ),
        // F16..F22: authority current-at-commit.
        fault(
            "P31-F16",
            "revision current at prepare",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "final freshness fence before swap",
            "registry advanced after prepare",
            "stale credential commits",
            "TIV-017 / LIV-016",
            "no new fact",
            "re-resolve and retry",
            "authority_revision::ar06_stale_handle_is_tiv017",
            "release-transaction-authority E01",
        ),
        fault(
            "P31-F17",
            "grant active at prepare",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "final freshness fence",
            "grant revoked between prepare and commit",
            "revoked grant commits",
            "TIV-017 / ECV",
            "no new fact",
            "deny and reconcile",
            "authority_freshness::revoked_grant_rejected",
            "release-transaction-authority E02",
        ),
        fault(
            "P31-F18",
            "policy in scope at prepare",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "final freshness fence",
            "policy narrowed after prepare",
            "narrowed policy commits",
            "TIV-017 / ECV",
            "no new fact",
            "deny under current policy",
            "authority_freshness::narrowed_policy_rejected",
            "release-transaction-authority E03",
        ),
        fault(
            "P31-F19",
            "handle from registry A",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "handle identity resolution",
            "foreign registry revision accepted",
            "foreign authority commits",
            "TIV-018 / LIV-018",
            "no new fact",
            "reject foreign source",
            "authority_revision::ar07_same_revision_different_identity_cannot_resolve",
            "release-transaction-authority E04",
        ),
        fault(
            "P31-F20",
            "source identity pinned at prepare",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "final freshness fence",
            "source identity replaced",
            "replaced source commits",
            "TIV-019 / LIV-019",
            "no new fact",
            "re-resolve source",
            "authority_revision::ar07_same_revision_different_identity_cannot_resolve",
            "release-transaction-authority E05",
        ),
        fault(
            "P31-F21",
            "store generation current at prepare",
            "CommitAuthorityGuard::check",
            "TestStoreAuthorityRegistry",
            "fresh-tx-1",
            "store owner fence",
            "store generation advanced",
            "stale store owner commits",
            "ECV-004 / LIV-020",
            "no new fact",
            "re-bind ownership",
            "store_authority_provenance::generation_fence",
            "release-transaction-authority E06",
        ),
        fault(
            "P31-F22",
            "fence equal at prepare",
            "commit_authorization_record",
            "CommitAuthorityWorkingSet",
            "fresh-tx-1",
            "validate-to-publish window",
            "revision moves in the validate→publish window",
            "window change published",
            "TIV-017 / LIV-021",
            "no new fact",
            "fence rejects; retry",
            "release_p31_surface (fence runs on every commit)",
            "release-transaction-authority E07",
        ),
        // F23..F28: recovery / idempotency / fact integrity.
        fault(
            "P31-F23",
            "identity already committed",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            swap,
            "redelivery with new material",
            "second fact for one identity",
            "TIV-006 / LIV-023",
            "one record, one consumption",
            "CONFLICT",
            "release_p31_surface::sp11_sp12_redelivery_is_idempotent_and_conflicting_material_rejected",
            "release-transaction-authority F01",
        ),
        fault(
            "P31-F24",
            "commit landed, ACK withheld",
            "ProtectedAppendState::commit",
            "ProtectedAppendState",
            "append-tx-1",
            "post-swap ACK stage",
            "ACK loss misclassified NOT_APPLIED",
            "blind re-execution",
            "TIV-022 / LIV-027",
            "one record retained",
            "COMMIT_ACK_UNKNOWN, query only",
            "release_p31_surface::sp10_ack_loss_retains_the_commit_and_is_query_only",
            "release-transaction-authority F02",
        ),
        fault(
            "P31-F25",
            "fact committed, index removed",
            "commit_recovery_view",
            "CommitAuthorityWorkingSet",
            "recover-tx-1",
            "read-only recovery",
            "missing index read as not committed",
            "empty index rebuilt silently",
            "TIV-010 / LIV-025",
            "fact retained, index missing",
            "RECOVERY_REQUIRED",
            "witness::cf03_missing_protected_index_is_tiv010",
            "release-transaction-authority G01",
        ),
        fault(
            "P31-F26",
            "index retained, fact removed",
            "verify_aggregate_integrity",
            "CommitAuthorityWorkingSet",
            "recover-tx-1",
            "read-only recovery",
            "dangling index accepted",
            "index without fact treated valid",
            "TIV-012 / LIV-026",
            "inconsistent planes",
            "RECOVERY_REQUIRED",
            "witness::cf_aggregate_integrity_rows",
            "release-transaction-authority G02",
        ),
        fault(
            "P31-F27",
            "stream retained, ledger destroyed",
            "ProtectedAppendState::recover",
            "ProtectedAppendState",
            "recover-tx-1",
            "read-only recovery",
            "volatile loss presented as durable",
            "durable recovery invented",
            "TIV-026 / LIV-028",
            "stream only",
            "VOLATILE_STATE_LOST",
            "protected_transaction::at10_ledger_loss_keeps_stream_and_classifies_volatile_loss",
            "release-transaction-authority G03",
        ),
        fault(
            "P31-F28",
            "ledger retained, stream destroyed",
            "ProtectedAppendState::recover",
            "ProtectedAppendState",
            "recover-tx-1",
            "read-only recovery",
            "lost stream plane silently rebuilt",
            "recovery without stream evidence",
            "TIV-023 / LIV-024",
            "ledger only",
            "RECOVERY_REQUIRED",
            "protected_transaction::at11_stream_loss_keeps_ledger_and_requires_recovery",
            "release-transaction-authority G04",
        ),
        // F29..F32: storage contract / durable admission / governance.
        fault(
            "P31-F29",
            "durable capability requested",
            "TransactionStateStore (in-memory)",
            "InMemoryTransactionStateStore",
            "store-tx-1",
            "conditional in-memory commit",
            "unsupported durability claimed supported",
            "durable capability fabricated",
            "TIV-029 / LIV-029",
            "in-memory only",
            "UNSUPPORTED",
            "release_p30_surface::external_store_rejects_every_durability_and_overclaim",
            "release-transaction-authority H01",
        ),
        fault(
            "P31-F30",
            "in-memory commit returned",
            "durable admission review",
            "InMemoryTransactionStateStore",
            "store-tx-1",
            "admission gate",
            "in-memory commit called durable",
            "durable ACK overclaim",
            "TIV-032 / FTV-020 / LIV-032",
            "no durable fact",
            "durable UNVERIFIED",
            "release_p31_surface::durable_admission_stays_partial_and_overclaim_is_rejected",
            "release-transaction-authority I01",
        ),
        fault(
            "P31-F31",
            "new adapter proposed",
            "storage contract review",
            "TransactionStateStore",
            "store-tx-1",
            "interface boundary",
            "second workflow state machine introduced",
            "duplicate runtime state machine",
            "TIV-033 / LIV-033",
            "no adapter admitted",
            "REJECTED",
            "storage_contract::no_second_state_machine",
            "release-transaction-authority H02",
        ),
        fault(
            "P31-F32",
            "prototype still PARTIAL",
            "durable prototype admission",
            "LocalDurablePrototypeAdmissionCandidate",
            "admission-1",
            "review only",
            "backend approved without authorization",
            "release gate opened without evidence",
            "TIV-034/TIV-036 / LIV-034/LIV-036",
            "no backend, RELEASE_BLOCKED",
            "PROTOTYPE_CONTRACT_PARTIAL",
            "release_p31_surface::durable_admission_stays_partial_and_overclaim_is_rejected",
            "release-transaction-authority I02/J01",
        ),
    ]
}

/// The 20 deterministic P31 threat rows.
#[must_use]
pub fn p31_threat_matrix() -> Vec<P31ThreatRow> {
    vec![
        threat(
            "P31-T01",
            "legacy two-ref protected entry",
            "call consume_and_append with two independent owners",
            "bypass the aggregate coordinator",
            "shim clones into ProtectedAppendState and runs the same single-swap algorithm",
            "PCV/TIV via shared driver / LIV-004",
        ),
        threat(
            "P31-T02",
            "append publication tail",
            "force two independent state publications",
            "observe stream advanced without ledger",
            "one aggregate assignment publishes stream+ledger+indexes together",
            "TIV-004 / LIV-008",
        ),
        threat(
            "P31-T03",
            "publication boundary",
            "panic or unwind between the two legacy materialization moves",
            "partial formal state after unwind",
            "aggregate path is single-swap; legacy panic safety honestly marked UNVERIFIED",
            "fault-model documented (no panic claim)",
        ),
        threat(
            "P31-T04",
            "witness issuance",
            "mint a witness for a fact with no capability domain",
            "domainless protected witness",
            "unified guard checks protected_index then fact_domains on every issuer",
            "PBV-022 / TIV-013",
        ),
        threat(
            "P31-T05",
            "witness issuance",
            "present the wrong capability domain for the fact",
            "domain/fact identity mismatch witnessed",
            "domain keyed by commit generation and validated in validate_candidate",
            "TIV-011/TIV-013",
        ),
        threat(
            "P31-T06",
            "authority revision",
            "reuse a stale CurrentAuthorityRevision at commit",
            "stale credential treated current",
            "live resolve plus final fence compare sealed verdicts before swap",
            "TIV-017 / LIV-016",
        ),
        threat(
            "P31-T07",
            "authority source",
            "present a foreign registry handle",
            "foreign authority source accepted",
            "handle source identity checked in resolve_current (TBV-006)",
            "TIV-018",
        ),
        threat(
            "P31-T08",
            "store ownership",
            "take over the store owner generation",
            "superseded owner continues to commit",
            "store owner fence and generation CAS in CommitAuthorityGuard",
            "ECV-004 / LIV-020",
        ),
        threat(
            "P31-T09",
            "transaction identity",
            "redeliver one identity with conflicting material",
            "duplicate/conflicting commit fact",
            "idempotency index compares material fingerprint before append",
            "TIV-006 / LIV-023",
        ),
        threat(
            "P31-T10",
            "ACK delivery",
            "lose the commit ACK and auto-retry",
            "double execution on ACK loss",
            "AckLost retains the fact; recovery is query-only idempotent replay",
            "TIV-022 / LIV-027",
        ),
        threat(
            "P31-T11",
            "recovery index",
            "corrupt or drop a recovery index",
            "missing index read as not committed",
            "recovery classifies RECOVERY_REQUIRED, never rebuilds empty state",
            "TIV-010/TIV-023",
        ),
        threat(
            "P31-T12",
            "volatile plane",
            "destroy in-memory ledger/stream state",
            "claim durable recovery from volatile loss",
            "volatile loss is an explicit verdict; durable recovery stays UNVERIFIED",
            "TIV-026 / LIV-028",
        ),
        threat(
            "P31-T13",
            "durable admission",
            "claim a durable backend from in-memory evidence",
            "durable overclaim / premature approval",
            "admission stays PARTIAL; reject_durable_overclaim fail-closes",
            "FTV-020 / LIV-032/LIV-034",
        ),
        threat(
            "P31-T14",
            "in-process execution",
            "run arbitrary in-process code to reach private constructors",
            "forge sealed permits/revisions/witnesses",
            "private fields, sealed types and pub(crate) mints; release probes assert E0451/E0603",
            "release probe E0451/E0603/E0616",
        ),
        threat(
            "P31-T15",
            "production gate",
            "elevate a TEST_ONLY witness to production",
            "production admission from test evidence",
            "uninhabited ProductionAuthorityRoot and production_durable_witness always errors",
            "PBV-013 / TBV-007",
        ),
        threat(
            "P31-T16",
            "frozen surfaces",
            "modify registry/opcode/HashV1 surfaces under P31",
            "frozen protocol drift",
            "P31 is additive; frozen counters re-asserted by every gate",
            "LIV-035 / TIV-035",
        ),
        threat(
            "P31-T17",
            "oracle provenance",
            "tamper expected codes or GOLDEN markers",
            "gate forced green by editing expected output",
            "independent oracle provenance + marker + count checks reject tamper",
            "TIV-036 / LIV-036",
        ),
        threat(
            "P31-T18",
            "credential reuse",
            "reuse one authority credential across transactions",
            "cross-transaction authority reuse",
            "transaction identity pinned in target and transaction_index uniqueness",
            "PCV-021 / LIV-022",
        ),
        threat(
            "P31-T19",
            "recorder pre-action path",
            "start the protected action before the durable commit",
            "action starts without a guarded commit",
            "counter increments only after the aggregate commit and witness push",
            "AUV-011/MGV",
        ),
        threat(
            "P31-T20",
            "release readiness",
            "open the release gate while blockers remain",
            "RELEASE_BLOCKED cleared without evidence",
            "readiness projection hard-codes RELEASE_BLOCKED and four zero counters",
            "LIV-036",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::liv::LinearizationIntegrityError as LIV;

    #[test]
    fn matrix_sizes_match_the_p31_spec() {
        assert_eq!(p31_fault_matrix().len(), 32);
        assert_eq!(p31_threat_matrix().len(), 20);
    }

    #[test]
    fn ids_are_sequential_and_unique() {
        let faults = p31_fault_matrix();
        for (index, row) in faults.iter().enumerate() {
            assert_eq!(row.fault_id, format!("P31-F{:02}", index + 1));
        }
        let threats = p31_threat_matrix();
        for (index, row) in threats.iter().enumerate() {
            assert_eq!(row.threat_id, format!("P31-T{:02}", index + 1));
        }
        let unique_faults: std::collections::BTreeSet<&str> =
            faults.iter().map(|row| row.fault_id).collect();
        assert_eq!(unique_faults.len(), 32);
        let unique_threats: std::collections::BTreeSet<&str> =
            threats.iter().map(|row| row.threat_id).collect();
        assert_eq!(unique_threats.len(), 20);
    }

    #[test]
    fn every_row_is_fully_populated_and_model_verified() {
        for row in p31_fault_matrix() {
            assert!(!row.preconditions.is_empty());
            assert!(!row.release_entry.is_empty());
            assert!(!row.state_owner.is_empty());
            assert!(!row.expected_diagnostic.is_empty());
            assert!(!row.test_reference.is_empty());
            assert!(!row.oracle_reference.is_empty());
            assert!(!row.recovery_verdict.is_empty());
            assert_eq!(row.evidence_level, MODEL);
        }
        for row in p31_threat_matrix() {
            assert!(!row.mitigation.is_empty());
            assert!(!row.diagnostic.is_empty());
            assert_eq!(row.evidence_level, MODEL);
        }
    }

    #[test]
    fn liv_governance_codes_used_by_the_matrix_are_real() {
        // Bind the LIV vocabulary the matrix references to real variants, so a
        // renamed code cannot silently drift the descriptive rows.
        assert_eq!(LIV::AggregatePublicationRejected.code(), "LIV-003");
        assert_eq!(LIV::LegacyWitnessEntryForProtectedFact.code(), "LIV-009");
        assert_eq!(LIV::StaleRevisionAtFinalCommit.code(), "LIV-016");
        assert_eq!(LIV::ReleaseReadinessIncorrectlyOpened.code(), "LIV-036");
    }
}
