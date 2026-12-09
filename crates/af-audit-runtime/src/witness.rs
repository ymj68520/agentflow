//! Action-bound audit commit witnesses (P20).
//!
//! Recorder availability is not a commit, and an in-model commit is not
//! production durability (INV-P20-02). The five [`CommitStatusLevel`]
//! steps make that distinction a type-level ordering:
//!
//! ```text
//! RECORDER_AVAILABLE -> AUDIT_APPEND_ACCEPTED -> AUDIT_COMMITTED_IN_MODEL
//!                   -> TEST_COMMIT_WITNESSED -> PRODUCTION_DURABLE_COMMIT_VERIFIED
//! ```
//!
//! The fifth step has no constructor: no real durable backend exists, so
//! [`AuditCommitWitness`] instances can only reach `TEST_COMMIT_WITNESSED`
//! through the test-only [`TestCommitAuthority`], which binds every witness
//! to a queryable in-model commit fact and to one concrete action.

use crate::binding::ProofBindingError;
use crate::integrity::DraftAuditDigest;
use crate::stream::{AuditRecord, AuditSeq, AuditStream, AuditStreamKey};
use std::collections::BTreeMap;

/// Fixed provenance marker for P20 test-only witnesses.
pub const TEST_ONLY_COMMIT_WITNESS_PROVENANCE: &str = "TEST_ONLY_AUDIT_COMMIT_WITNESS";
/// Marker showing production durable verification is unreachable.
pub const PRODUCTION_DURABLE_COMMIT_BLOCKED: &str = "PRODUCTION_DURABLE_COMMIT_BLOCKED";

/// The execution environment an admission decision is made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionEnvironment {
    /// Deterministic in-process model; test witnesses are sufficient.
    Test,
    /// Production path; requires the unreachable durable commit level.
    Production,
}

impl ExecutionEnvironment {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ExecutionEnvironment::Test => "TEST_ENVIRONMENT",
            ExecutionEnvironment::Production => "PRODUCTION_ENVIRONMENT",
        }
    }
}

/// The five commit-status levels (task §5.1). Ordering carries the
/// strictness ordering; the top level is unreachable in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CommitStatusLevel {
    /// The recorder process is reachable.
    RecorderAvailable,
    /// An append was accepted; the record may still be staged.
    AuditAppendAccepted,
    /// The commit landed in the in-model transaction.
    AuditCommittedInModel,
    /// An independent test-only observation witnessed the commit.
    TestCommitWitnessed,
    /// A real cross-process durable storage acknowledgement (unreachable).
    ProductionDurableCommitVerified,
}

impl CommitStatusLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CommitStatusLevel::RecorderAvailable => "RECORDER_AVAILABLE",
            CommitStatusLevel::AuditAppendAccepted => "AUDIT_APPEND_ACCEPTED",
            CommitStatusLevel::AuditCommittedInModel => "AUDIT_COMMITTED_IN_MODEL",
            CommitStatusLevel::TestCommitWitnessed => "TEST_COMMIT_WITNESSED",
            CommitStatusLevel::ProductionDurableCommitVerified => {
                "PRODUCTION_DURABLE_COMMIT_VERIFIED"
            }
        }
    }

    /// Whether this is the (unreachable) production durable level.
    #[must_use]
    pub const fn is_production_durable(self) -> bool {
        matches!(self, CommitStatusLevel::ProductionDurableCommitVerified)
    }

    /// Whether the level proves an actual commit (not merely availability).
    #[must_use]
    pub const fn is_committed(self) -> bool {
        matches!(
            self,
            CommitStatusLevel::AuditCommittedInModel
                | CommitStatusLevel::TestCommitWitnessed
                | CommitStatusLevel::ProductionDurableCommitVerified
        )
    }
}

/// A queryable in-model commit fact. Witnesses must correspond to a fact
/// held here; a caller-supplied `committed = true` boolean is not evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCommitFact {
    /// Owning stream.
    pub stream: AuditStreamKey,
    /// Committed sequence.
    pub seq: AuditSeq,
    /// Record digest observed at commit time.
    pub record_digest: DraftAuditDigest,
    /// Audit append identity (idempotency key).
    pub audit_append_identity: String,
    /// Monotonic commit generation / transaction identity.
    pub commit_generation: u64,
    /// Reached commit status.
    pub status: CommitStatusLevel,
}

/// Request to commit one appended record inside the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCommitRequest<'a> {
    /// Stream the record belongs to.
    pub stream: &'a AuditStreamKey,
    /// Sequence to commit.
    pub seq: AuditSeq,
    /// Audit append identity (must match the record idempotency key).
    pub audit_append_identity: &'a str,
}

/// Receipt for one in-model commit; the only input to witness issuance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCommitReceipt {
    /// Committed stream.
    pub stream: AuditStreamKey,
    /// Committed sequence.
    pub seq: AuditSeq,
    /// Observed record digest.
    pub record_digest: DraftAuditDigest,
    /// Audit append identity.
    pub audit_append_identity: String,
    /// Commit generation.
    pub commit_generation: u64,
}

/// The action/intent binding a witness must satisfy (task §5.2). This is a
/// plain request object; the sealed [`AuditCommitWitness`] is produced only
/// by [`TestCommitAuthority::issue_test_witness`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessBindingRequest {
    /// Protected action id.
    pub action_id: String,
    /// Exact intent digest.
    pub exact_intent_digest: DraftAuditDigest,
    /// Authority proof reference (proof id).
    pub authority_proof_reference: String,
    /// Authority revision.
    pub authority_revision: u64,
    /// Bound run.
    pub run_id: String,
    /// Bound epoch.
    pub execution_epoch: u64,
}

/// The context a witness is verified against at action start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessVerificationContext {
    /// Action requesting admission.
    pub action_id: String,
    /// Current run.
    pub run_id: String,
    /// Current epoch.
    pub execution_epoch: u64,
    /// Current exact intent digest.
    pub exact_intent_digest: DraftAuditDigest,
    /// Authority revision currently held.
    pub expected_authority_revision: u64,
    /// Execution environment.
    pub environment: ExecutionEnvironment,
}

/// The sealed commit witness. Private fields, no public constructor: only
/// the test commit authority can produce one, and only at the test-witness
/// level. Read-only accessors expose the bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditCommitWitness {
    stream: AuditStreamKey,
    seq: AuditSeq,
    record_digest: DraftAuditDigest,
    audit_append_identity: String,
    action_id: String,
    exact_intent_digest: DraftAuditDigest,
    authority_proof_reference: String,
    authority_revision: u64,
    run_id: String,
    execution_epoch: u64,
    commit_generation: u64,
    status: CommitStatusLevel,
    provenance: &'static str,
}

impl AuditCommitWitness {
    /// Bound stream.
    #[must_use]
    pub fn stream(&self) -> &AuditStreamKey {
        &self.stream
    }
    /// Bound sequence.
    #[must_use]
    pub const fn seq(&self) -> AuditSeq {
        self.seq
    }
    /// Bound record digest.
    #[must_use]
    pub fn record_digest(&self) -> &DraftAuditDigest {
        &self.record_digest
    }
    /// Audit append identity.
    #[must_use]
    pub fn audit_append_identity(&self) -> &str {
        &self.audit_append_identity
    }
    /// Bound action id.
    #[must_use]
    pub fn action_id(&self) -> &str {
        &self.action_id
    }
    /// Bound intent digest.
    #[must_use]
    pub fn exact_intent_digest(&self) -> &DraftAuditDigest {
        &self.exact_intent_digest
    }
    /// Referenced authority proof id.
    #[must_use]
    pub fn authority_proof_reference(&self) -> &str {
        &self.authority_proof_reference
    }
    /// Bound authority revision.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
    /// Bound run.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    /// Bound epoch.
    #[must_use]
    pub const fn execution_epoch(&self) -> u64 {
        self.execution_epoch
    }
    /// Commit generation.
    #[must_use]
    pub const fn commit_generation(&self) -> u64 {
        self.commit_generation
    }
    /// Reached commit status.
    #[must_use]
    pub const fn status(&self) -> CommitStatusLevel {
        self.status
    }
    /// Fixed test-only provenance.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
}

/// P30 recovery classification for one protected commit transaction,
/// evaluated against the commit authority's working set. Missing planes are
/// explicit verdicts rather than inferred successes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedCommitRecoveryState {
    /// The transaction index resolves to a fact that carries its domain.
    CommittedInModel {
        /// Commit generation of the fact.
        generation: u64,
    },
    /// Fact exists but its capability domain entry is missing.
    FactWithoutDomain(u64),
    /// Indexes exist but the referenced fact was destroyed.
    IndexWithoutFact(u64),
    /// No transaction identity is known to the authority.
    OutcomeUnknown(String),
}

impl ProtectedCommitRecoveryState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::CommittedInModel { .. } => "COMMITTED_IN_MODEL",
            Self::FactWithoutDomain(_) => "RECOVERY_REQUIRED",
            Self::IndexWithoutFact(_) => "SNAPSHOT_INCONSISTENT",
            Self::OutcomeUnknown(_) => "OUTCOME_UNKNOWN",
        }
    }
}

/// P30 unified working set of the commit authority. The fact log, the
/// capability-domain side table, the idempotency index, the transaction
/// index and staging live in one swappable owner, so a protected commit
/// P32 authoritative three-state protection class for a committed fact.
/// It is committed in the same [`CommitAuthorityWorkingSet`] candidate as
/// the fact itself, so classification does not rely on separately removable
/// indexes. `UNKNOWN` is fail-closed: witness issuance is refused rather than
/// defaulting a fact to general.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitFactProtectionClass {
    /// A protected fact committed through the full authority/domain path.
    Protected,
    /// A general (non-protected) fact committed through the general path.
    General,
    /// The authoritative class cannot be established; fail closed.
    #[default]
    Unknown,
}

impl CommitFactProtectionClass {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Protected => "PROTECTED",
            Self::General => "GENERAL",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// publishes all of them together (INV-P30-02). No field is reachable
/// outside this module.
#[derive(Debug, Clone, Default)]
struct CommitAuthorityWorkingSet {
    facts: Vec<ModelCommitFact>,
    generation: u64,
    /// Staged append identities (accepted but not yet committed).
    staged: BTreeMap<String, CommitStatusLevel>,
    /// P29: capability domain recorded per commit generation.
    fact_domains: BTreeMap<u64, crate::capability::ProtectedCapabilityDomain>,
    /// P29: idempotency index from (stream, seq, append identity) to generation.
    protected_index: BTreeMap<(String, u64, String), u64>,
    /// P30: transaction identity → commit generation recovery index.
    transaction_index: BTreeMap<String, u64>,
    /// P32: authoritative protection class per generation, committed with the fact.
    protection_class: BTreeMap<u64, CommitFactProtectionClass>,
}

/// The trusted in-model commit authority. It owns the queryable fact log
/// and the monotonic commit generation; callers present stream records,
/// never self-declared commit booleans. P29 added the capability-domain side
/// table (protected facts only) and the idempotency index; P30 moves every
/// protected-commit state into one swappable working set
/// ([`CommitAuthorityWorkingSet`]) and requires a sealed current-revision
/// verdict minted at the commit point, so one target can never mint two
/// conflicting facts and every protected fact keeps its TEST_ONLY/
/// authority-issued origin end to end.
#[derive(Debug, Clone, Default)]
pub struct TestCommitAuthority {
    working: CommitAuthorityWorkingSet,
}

impl TestCommitAuthority {
    /// Creates an empty authority.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an append acceptance. The record is staged; a staged append
    /// must never satisfy the action gate.
    pub fn accept_append(&mut self, audit_append_identity: &str) {
        self.working.staged.insert(
            audit_append_identity.to_string(),
            CommitStatusLevel::AuditAppendAccepted,
        );
    }

    /// Whether an append identity is only staged (never committed).
    #[must_use]
    pub fn is_staged_only(&self, audit_append_identity: &str) -> bool {
        self.working.staged.contains_key(audit_append_identity)
            && !self
                .working
                .facts
                .iter()
                .any(|fact| fact.audit_append_identity == audit_append_identity)
    }

    /// Commits an appended GENERAL (non-protected) record inside the model.
    /// The real stream is the source of truth: the record, sequence and
    /// digest are read from it, not from caller input.
    ///
    /// P28 (INV-P28-02/04): protected-category records are refused here.
    /// Encoding validity alone never authorizes them; they must use
    /// [`Self::commit_authorization_record`] with a target-bound full
    /// binding verification (PAV-023).
    ///
    /// # Errors
    /// PBV-009 on stream/seq/digest/identity mismatch or protected material;
    /// PBV-011 when the append was never accepted.
    pub fn commit_in_model(
        &mut self,
        stream: &AuditStream,
        request: &ModelCommitRequest<'_>,
    ) -> Result<ModelCommitReceipt, ProofBindingError> {
        if !self
            .working
            .staged
            .contains_key(request.audit_append_identity)
        {
            return Err(ProofBindingError::RecorderAvailableMasqueradesCommit {
                detail: "cannot commit an append that was never accepted".to_string(),
            });
        }
        if stream.key() != request.stream {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "commit request targets a different stream than the record".to_string(),
            });
        }
        let record = Self::record_at(stream, request.seq)?;
        if record.core.idempotency_key != request.audit_append_identity {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "append identity does not match the record idempotency key".to_string(),
            });
        }
        if crate::stream::is_protected_category(&record.core.record_type) {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: format!(
                    "protected record {} requires the full-binding authorization entry (PAV-023)",
                    record.core.record_type
                ),
            });
        }
        self.insert_commit_fact(stream, request)
    }

    /// P30 mandatory protected authorization commit. The sealed
    /// [`crate::commit_binding::VerifiedCommitTarget`] proves the full
    /// authorization binding against this exact live stream record; the
    /// current authority revision is re-resolved from the live registry at
    /// the commit point and carried in a sealed
    /// [`crate::authority_source::CurrentAuthorityRevision`] rather than a
    /// caller number (INV-P30-03). Fact, capability domain, idempotency
    /// index and transaction index are built together on a cloned working
    /// set and become observable through one swap (INV-P30-02). An
    /// idempotent redelivery returns the existing receipt; conflicting
    /// material is rejected.
    ///
    /// # Errors
    /// TIV-009..021 structural/current-revision violations, or a carried
    /// PCV binding rejection (PCV-021..027).
    #[allow(clippy::too_many_arguments)]
    pub fn commit_authorization_record(
        &mut self,
        stream: &AuditStream,
        request: &ModelCommitRequest<'_>,
        target: &crate::commit_binding::VerifiedCommitTarget,
        domain: &crate::capability::VerifiedPermitDomain,
        transaction_identity: &str,
        authority: &crate::authority_source::TestAuthoritySourceRegistry,
        handle: &crate::authority_source::VerifiedAuthoritySnapshotHandle,
        injection: Option<crate::protected_transaction::TransactionFaultStage>,
    ) -> Result<ModelCommitReceipt, crate::tiv::TransactionIntegrityError> {
        use crate::pcv::PermitConsumptionError as PCV;
        use crate::protected_transaction::TransactionFaultStage as Stage;
        use crate::tiv::TransactionIntegrityError as TIV;

        if injection == Some(Stage::BuildCommitFact) {
            return Err(TIV::CommitAggregatePublicationRejected);
        }
        if !self
            .working
            .staged
            .contains_key(request.audit_append_identity)
        {
            return Err(TIV::BindingRejection(PCV::UnknownRecoveryVerdictRequired));
        }
        if stream.key().identity_material() != target.stream_identity()
            || request.stream.identity_material() != target.stream_identity()
        {
            return Err(TIV::BindingRejection(PCV::CommitTargetMaterialChanged));
        }
        if request.seq != target.seq() {
            return Err(TIV::BindingRejection(PCV::CommitTargetHeadAdvanced));
        }
        if request.audit_append_identity != target.record_key() {
            return Err(TIV::BindingRejection(
                PCV::CommitTargetReusedAcrossTransaction,
            ));
        }
        let record = Self::record_at(stream, request.seq)
            .map_err(|_| TIV::BindingRejection(PCV::CommitTargetMaterialChanged))?;
        if record.core.idempotency_key != target.record_key() {
            return Err(TIV::BindingRejection(
                PCV::CommitTargetReusedAcrossTransaction,
            ));
        }
        if crate::commitment_canonical::parse_bound_v2_key(&record.core.idempotency_key).is_err() {
            return Err(TIV::BindingRejection(PCV::CommitTargetMaterialChanged));
        }
        // P0-3: the current revision is a live registry resolution, never a
        // caller number. A stale/foreign/replaced source fails here.
        let current = authority
            .resolve_current_revision(handle)
            .map_err(|error| crate::tiv::map_resolution_to_tiv(&error))?;
        target.revalidate(stream, &current, transaction_identity)?;

        let index_key = (
            stream.key().identity_material(),
            request.seq.raw(),
            request.audit_append_identity.to_string(),
        );
        if let Some(existing_generation) = self.working.protected_index.get(&index_key) {
            let Some(fact) = self
                .working
                .facts
                .iter()
                .find(|fact| fact.commit_generation == *existing_generation)
            else {
                return Err(TIV::IndexPointsToMissingFact);
            };
            // Idempotent redelivery: same stream/seq/identity and digest
            // returns the existing fact without a new generation.
            if fact.record_digest == record.digest {
                return Ok(ModelCommitReceipt {
                    stream: fact.stream.clone(),
                    seq: fact.seq,
                    record_digest: fact.record_digest.clone(),
                    audit_append_identity: fact.audit_append_identity.clone(),
                    commit_generation: fact.commit_generation,
                });
            }
            return Err(TIV::BindingRejection(PCV::DuplicateCommitFactConflict));
        }
        // Same transaction identity may not open a second protected fact.
        if let Some(existing_generation) = self.working.transaction_index.get(transaction_identity)
        {
            let same_fact = self
                .working
                .facts
                .iter()
                .any(|fact| fact.commit_generation == *existing_generation);
            if same_fact {
                return Err(TIV::BindingRejection(PCV::DuplicateCommitFactConflict));
            }
            return Err(TIV::RecoveryLineageBroken);
        }

        if injection == Some(Stage::UpdateIndex) {
            return Err(TIV::CommitAggregatePublicationRejected);
        }
        // Build the complete candidate on a clone; the formal owner is not
        // touched until every fact/domain/index entry exists and validates.
        let mut candidate = self.working.clone();
        let receipt = Self::insert_commit_fact_working(&mut candidate, stream, request)
            .map_err(|_| TIV::CommitWorkingSetCorrupted)?;
        candidate
            .fact_domains
            .insert(receipt.commit_generation, domain.domain());
        candidate
            .protected_index
            .insert(index_key.clone(), receipt.commit_generation);
        candidate
            .transaction_index
            .insert(transaction_identity.to_string(), receipt.commit_generation);
        Self::validate_candidate(
            &candidate,
            &index_key,
            transaction_identity,
            receipt.commit_generation,
        )?;

        // P31 INV-P31-03 final-commit freshness fence. The authority is
        // resolved a second time immediately before the single working-set
        // swap and the sealed verdict must still equal the one validated
        // above. The registry is borrowed immutably for this call and this
        // authority is the sole mutable owner, so under deterministic
        // single-owner serialization the two resolutions agree; any cross-call
        // revision advance, source replacement or foreign handle is rejected
        // here rather than published (the P31 LIV-016/017/021 condition,
        // expressed through the frozen TIV-017 vocabulary this entry already
        // exposes). This is an in-process linearization fence, not a
        // distributed or production authority guarantee.
        let fence = authority
            .resolve_current_revision(handle)
            .map_err(|error| crate::tiv::map_resolution_to_tiv(&error))?;
        if fence != current {
            return Err(TIV::CurrentRevisionAdvanced);
        }

        if injection == Some(Stage::PublishModelState) {
            return Err(TIV::CommitAggregatePublicationRejected);
        }
        self.working = candidate;
        Ok(receipt)
    }

    /// Validates one freshly built commit candidate: the fact, its domain
    /// and both index entries must reference the same generation before the
    /// candidate is allowed to publish.
    fn validate_candidate(
        working: &CommitAuthorityWorkingSet,
        index_key: &(String, u64, String),
        transaction_identity: &str,
        generation: u64,
    ) -> Result<(), crate::tiv::TransactionIntegrityError> {
        use crate::tiv::TransactionIntegrityError as TIV;
        if !working
            .facts
            .iter()
            .any(|fact| fact.commit_generation == generation)
        {
            return Err(TIV::CommitWorkingSetCorrupted);
        }
        if !working.fact_domains.contains_key(&generation) {
            return Err(TIV::CommitFactWithoutDomain);
        }
        match working.protected_index.get(index_key) {
            Some(found) if *found == generation => {}
            Some(_) => return Err(TIV::DomainGenerationMismatch),
            None => return Err(TIV::CommitFactWithoutIndex),
        }
        match working.transaction_index.get(transaction_identity) {
            Some(found) if *found == generation => {}
            Some(_) => return Err(TIV::DomainGenerationMismatch),
            None => return Err(TIV::CommitFactWithoutIndex),
        }
        Ok(())
    }

    /// Whole-aggregate integrity scan used by recovery and the spec gate.
    /// Every protected index entry must resolve to a fact carrying a domain,
    /// every domain must resolve to a fact, and every transaction index must
    /// resolve to a committed generation.
    ///
    /// # Errors
    /// TIV-009/010/011/012/023 on the first inconsistency found.
    pub fn verify_aggregate_integrity(&self) -> Result<(), crate::tiv::TransactionIntegrityError> {
        use crate::tiv::TransactionIntegrityError as TIV;
        for ((stream_material, seq, append_identity), generation) in &self.working.protected_index {
            let Some(fact) = self
                .working
                .facts
                .iter()
                .find(|fact| fact.commit_generation == *generation)
            else {
                return Err(TIV::IndexPointsToMissingFact);
            };
            if fact.stream.identity_material() != *stream_material
                || fact.seq.raw() != *seq
                || &fact.audit_append_identity != append_identity
            {
                return Err(TIV::CommitFactWithoutIndex);
            }
            if !self.working.fact_domains.contains_key(generation) {
                return Err(TIV::CommitFactWithoutDomain);
            }
        }
        for generation in self.working.fact_domains.keys() {
            if !self
                .working
                .facts
                .iter()
                .any(|fact| &fact.commit_generation == generation)
            {
                return Err(TIV::DomainGenerationMismatch);
            }
            // Reverse check: every protected fact needs an idempotency index
            // and a transaction index, or the aggregate is incomplete (CF-03).
            if !self
                .working
                .protected_index
                .values()
                .any(|candidate| candidate == generation)
            {
                return Err(TIV::CommitFactWithoutIndex);
            }
            if !self
                .working
                .transaction_index
                .values()
                .any(|candidate| candidate == generation)
            {
                return Err(TIV::RecoveryLineageBroken);
            }
        }
        for generation in self.working.transaction_index.values() {
            if !self
                .working
                .facts
                .iter()
                .any(|fact| &fact.commit_generation == generation)
            {
                return Err(TIV::RecoveryLineageBroken);
            }
        }
        Ok(())
    }

    /// P30 protected witness issuance. Beyond the ordinary fact/receipt
    /// matching, the generation must carry a capability domain entry: a fact
    /// whose domain went missing can never witness (CF-11, TIV-013).
    ///
    /// # Errors
    /// TIV-013 when the domain entry is absent; TIV-015 on a corrupted or
    /// mismatched fact.
    pub fn issue_protected_test_witness(
        &self,
        receipt: &ModelCommitReceipt,
        binding: &WitnessBindingRequest,
    ) -> Result<AuditCommitWitness, crate::tiv::TransactionIntegrityError> {
        use crate::tiv::TransactionIntegrityError as TIV;
        let Some(fact) = self
            .working
            .facts
            .iter()
            .find(|fact| fact.commit_generation == receipt.commit_generation)
        else {
            return Err(TIV::CommitWorkingSetCorrupted);
        };
        if fact.stream != receipt.stream
            || fact.seq != receipt.seq
            || fact.record_digest != receipt.record_digest
            || fact.audit_append_identity != receipt.audit_append_identity
        {
            return Err(TIV::CommitWorkingSetCorrupted);
        }
        if !self
            .working
            .fact_domains
            .contains_key(&receipt.commit_generation)
        {
            return Err(TIV::ProtectedWitnessDomainMissing);
        }
        Ok(Self::build_witness(fact, binding))
    }

    /// Recovery classification for one transaction identity. The query
    /// never invents a fact: missing planes produce explicit UNKNOWN or
    /// inconsistent verdicts.
    #[must_use]
    pub fn commit_recovery_view(&self, transaction_identity: &str) -> ProtectedCommitRecoveryState {
        let Some(generation) = self.working.transaction_index.get(transaction_identity) else {
            return ProtectedCommitRecoveryState::OutcomeUnknown(transaction_identity.to_string());
        };
        let fact_present = self
            .working
            .facts
            .iter()
            .any(|fact| &fact.commit_generation == generation);
        let domain_present = self.working.fact_domains.contains_key(generation);
        match (fact_present, domain_present) {
            (true, true) => ProtectedCommitRecoveryState::CommittedInModel {
                generation: *generation,
            },
            (true, false) => ProtectedCommitRecoveryState::FactWithoutDomain(*generation),
            (false, _) => ProtectedCommitRecoveryState::IndexWithoutFact(*generation),
        }
    }

    /// Deterministic corruption hooks for recovery tests; test-only.
    #[cfg(test)]
    pub(crate) fn simulate_domain_removal(&mut self, generation: u64) {
        self.working.fact_domains.remove(&generation);
    }

    /// Deterministic corruption hook: removes one fact while its indexes
    /// remain, creating a dangling index (CF-05/CF-12).
    #[cfg(test)]
    pub(crate) fn simulate_fact_removal(&mut self, generation: u64) {
        self.working
            .facts
            .retain(|fact| fact.commit_generation != generation);
    }

    /// Deterministic corruption hook: removes one protected index entry.
    #[cfg(test)]
    pub(crate) fn simulate_protected_index_removal(
        &mut self,
        stream_material: &str,
        seq: u64,
        append_identity: &str,
    ) {
        self.working.protected_index.remove(&(
            stream_material.to_string(),
            seq,
            append_identity.to_string(),
        ));
    }

    /// P32 test-only: removes the authoritative protection class so the fact
    /// becomes UNKNOWN. Witness issuance must then fail closed (FC-07).
    #[cfg(test)]
    pub(crate) fn simulate_protection_class_loss(&mut self, generation: u64) {
        self.working.protection_class.remove(&generation);
    }

    /// P29: capability domain recorded for one committed fact, if any.
    /// General (non-protected) facts have no capability domain.
    #[must_use]
    pub fn fact_domain(
        &self,
        commit_generation: u64,
    ) -> Option<crate::capability::ProtectedCapabilityDomain> {
        self.working.fact_domains.get(&commit_generation).copied()
    }

    /// Shared fact insertion; all structural checks already ran.
    fn insert_commit_fact(
        &mut self,
        stream: &AuditStream,
        request: &ModelCommitRequest<'_>,
    ) -> Result<ModelCommitReceipt, ProofBindingError> {
        Self::insert_commit_fact_working(&mut self.working, stream, request)
    }

    /// Fact insertion against an explicit working set (candidate or formal).
    fn insert_commit_fact_working(
        working: &mut CommitAuthorityWorkingSet,
        stream: &AuditStream,
        request: &ModelCommitRequest<'_>,
    ) -> Result<ModelCommitReceipt, ProofBindingError> {
        let record = Self::record_at(stream, request.seq)?;
        working.generation += 1;
        // P32: authoritative protection class committed with the fact,
        // derived from the immutable stream record category rather than the
        // separately removable indexes.
        let class = if crate::stream::is_protected_category(&record.core.record_type) {
            CommitFactProtectionClass::Protected
        } else {
            CommitFactProtectionClass::General
        };
        let fact = ModelCommitFact {
            stream: stream.key().clone(),
            seq: request.seq,
            record_digest: record.digest.clone(),
            audit_append_identity: request.audit_append_identity.to_string(),
            commit_generation: working.generation,
            status: CommitStatusLevel::AuditCommittedInModel,
        };
        let receipt = ModelCommitReceipt {
            stream: fact.stream.clone(),
            seq: fact.seq,
            record_digest: fact.record_digest.clone(),
            audit_append_identity: fact.audit_append_identity.clone(),
            commit_generation: fact.commit_generation,
        };
        working.protection_class.insert(working.generation, class);
        working.facts.push(fact);
        Ok(receipt)
    }

    /// Authoritative three-state classification (P32). The class is read from
    /// the working-set field committed with the fact; a generation absent
    /// from that map resolves to [`CommitFactProtectionClass::Unknown`] and
    /// must fail closed at witness issuance instead of defaulting to general.
    #[must_use]
    pub fn classify_fact(&self, commit_generation: u64) -> CommitFactProtectionClass {
        self.working
            .protection_class
            .get(&commit_generation)
            .copied()
            .unwrap_or(CommitFactProtectionClass::Unknown)
    }

    /// Shared witness construction once the fact/binding checks have passed.
    fn build_witness(
        fact: &ModelCommitFact,
        binding: &WitnessBindingRequest,
    ) -> AuditCommitWitness {
        AuditCommitWitness {
            stream: fact.stream.clone(),
            seq: fact.seq,
            record_digest: fact.record_digest.clone(),
            audit_append_identity: fact.audit_append_identity.clone(),
            action_id: binding.action_id.clone(),
            exact_intent_digest: binding.exact_intent_digest.clone(),
            authority_proof_reference: binding.authority_proof_reference.clone(),
            authority_revision: binding.authority_revision,
            run_id: binding.run_id.clone(),
            execution_epoch: binding.execution_epoch,
            commit_generation: fact.commit_generation,
            status: CommitStatusLevel::TestCommitWitnessed,
            provenance: TEST_ONLY_COMMIT_WITNESS_PROVENANCE,
        }
    }

    /// Issues a sealed test-only witness for one committed receipt and one
    /// concrete action binding.
    ///
    /// # Errors
    /// PBV-009 when the receipt has no matching commit fact.
    pub fn issue_test_witness(
        &mut self,
        receipt: &ModelCommitReceipt,
        binding: &WitnessBindingRequest,
    ) -> Result<AuditCommitWitness, ProofBindingError> {
        let Some(fact) = self
            .working
            .facts
            .iter()
            .find(|fact| fact.commit_generation == receipt.commit_generation)
        else {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "witness issuance requires a queryable commit fact".to_string(),
            });
        };
        if fact.stream != receipt.stream
            || fact.seq != receipt.seq
            || fact.record_digest != receipt.record_digest
            || fact.audit_append_identity != receipt.audit_append_identity
        {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "receipt does not match the stored commit fact".to_string(),
            });
        }
        // P32 (INV-P32-03): witness issuance uses the authoritative
        // three-state class committed with the fact, not the separately
        // removable indexes. PROTECTED requires a capability domain; GENERAL
        // takes the general path; UNKNOWN fails closed rather than defaulting
        // to general. The P31 three-signal `is_protected_fact` remains a
        // defense-in-depth cross-check inside the protected branch.
        match self.classify_fact(receipt.commit_generation) {
            CommitFactProtectionClass::Protected => {
                let domain_present = self
                    .working
                    .fact_domains
                    .contains_key(&receipt.commit_generation);
                if !domain_present || !self.is_protected_fact(fact) {
                    return Err(ProofBindingError::ProtectedWitnessGuardRejected {
                        detail: format!(
                            "protected commit generation {} requires a capability domain and \
                             consistent protected metadata at witness issuance (PBV-022); \
                             no entry can bypass the protected guard",
                            receipt.commit_generation
                        ),
                    });
                }
            }
            CommitFactProtectionClass::General => {
                // A general fact must not carry protected metadata.
                if self.is_protected_fact(fact) {
                    return Err(ProofBindingError::ProtectedWitnessGuardRejected {
                        detail: format!(
                            "general-classified fact {} carries protected metadata (PBV-022)",
                            receipt.commit_generation
                        ),
                    });
                }
            }
            CommitFactProtectionClass::Unknown => {
                return Err(ProofBindingError::ProtectedWitnessGuardRejected {
                    detail: format!(
                        "commit generation {} has an unknown protection class; witness \
                         issuance fails closed rather than defaulting to general (LSV-014/PBV-022)",
                        receipt.commit_generation
                    ),
                });
            }
        }
        Ok(Self::build_witness(fact, binding))
    }

    /// Fail-closed protected-fact classification from the three controlled
    /// metadata tables, without trusting any single index. A generation is
    /// protected when its domain entry exists, its protected idempotency
    /// index entry exists, or the transaction index resolves to it. A fully
    /// stripped working set is independently rejected by
    /// [`Self::verify_aggregate_integrity`] before witness issuance is
    /// trusted. General facts appear in none of the three tables.
    fn is_protected_fact(&self, fact: &ModelCommitFact) -> bool {
        let protected_key = (
            fact.stream.identity_material(),
            fact.seq.raw(),
            fact.audit_append_identity.clone(),
        );
        self.working.protected_index.contains_key(&protected_key)
            || self
                .working
                .fact_domains
                .contains_key(&fact.commit_generation)
            || self
                .working
                .transaction_index
                .values()
                .any(|generation| *generation == fact.commit_generation)
    }

    /// Explicitly unreachable production-durable constructor.
    ///
    /// # Errors
    /// PBV-013 always: no real durable backend exists in this workspace.
    pub fn production_durable_witness(
        &self,
        _receipt: &ModelCommitReceipt,
    ) -> Result<AuditCommitWitness, ProofBindingError> {
        Err(ProofBindingError::TestWitnessMasqueradesProduction {
            detail:
                "production durable commit has no constructor; PRODUCTION_DURABLE_COMMIT_BLOCKED"
                    .to_string(),
        })
    }

    /// P21: issues a witness only when the committed record actually
    /// promises the presented pre-commit binding through its idempotency
    /// key (INV-P21-02). A post-commit action context cannot be attached
    /// to an unrelated record: the commitment check fails first.
    ///
    /// # Errors
    /// MGV-007 on any record/binding mismatch; PBV-009 when the receipt
    /// has no matching commit fact.
    pub fn issue_bound_test_witness(
        &mut self,
        receipt: &ModelCommitReceipt,
        binding: &WitnessBindingRequest,
        precommit: &crate::precommit::PreCommitActionBinding,
        record: &crate::stream::AuditRecord,
    ) -> Result<AuditCommitWitness, crate::admission::MandatoryGateError> {
        crate::precommit::verify_committed_binding(precommit, record)?;
        // P26 INV-P26-03: a record that authorizes a new witness must carry
        // a canonical V2 commitment key. The strict parser is the single
        // legal-domain rule, so a String-generator bypass cannot reach here.
        if crate::commitment_canonical::parse_bound_v2_key(&record.core.idempotency_key).is_err() {
            return Err(crate::admission::MandatoryGateError::PostCommitRebinding {
                detail: format!(
                    "witness rejected: non-canonical commitment key (ECV-019): {}",
                    record.core.idempotency_key
                ),
            });
        }
        if binding.action_id != precommit.action_id
            || binding.exact_intent_digest != precommit.exact_intent_digest
            || binding.run_id != precommit.run_id
            || binding.execution_epoch != precommit.execution_epoch
            || binding.authority_revision != precommit.authority_revision
        {
            return Err(crate::admission::MandatoryGateError::PostCommitRebinding {
                detail: "witness request binds a different context than the committed record"
                    .to_string(),
            });
        }
        self.issue_test_witness(receipt, binding).map_err(|error| {
            crate::admission::MandatoryGateError::CommitWitnessBindingMismatch {
                detail: error.to_string(),
            }
        })
    }

    /// P21: verifies a bound witness against the real stream, the stored
    /// facts, the current context and the committed pre-commit binding.
    ///
    /// # Errors
    /// MGV-007/MGV-008 on any mismatch.
    pub fn verify_bound_witness(
        &self,
        witness: &AuditCommitWitness,
        stream: &AuditStream,
        context: &WitnessVerificationContext,
        precommit: &crate::precommit::PreCommitActionBinding,
    ) -> Result<(), crate::admission::MandatoryGateError> {
        self.verify_witness(witness, stream, context)
            .map_err(|error| {
                crate::admission::MandatoryGateError::CommitWitnessBindingMismatch {
                    detail: error.to_string(),
                }
            })?;
        let record = Self::record_at(stream, witness.seq()).map_err(|error| {
            crate::admission::MandatoryGateError::CommitWitnessBindingMismatch {
                detail: error.to_string(),
            }
        })?;
        crate::precommit::verify_committed_binding(precommit, record)
    }

    /// All queryable commit facts.
    #[must_use]
    pub fn facts(&self) -> &[ModelCommitFact] {
        &self.working.facts
    }

    /// Current commit generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.working.generation
    }

    /// Verifies a witness against the real stream, the stored commit facts
    /// and the current action context (task §5.4, all thirteen checks).
    ///
    /// # Errors
    /// PBV-006/009/010/011/013 on any mismatch or overstated claim.
    pub fn verify_witness(
        &self,
        witness: &AuditCommitWitness,
        stream: &AuditStream,
        context: &WitnessVerificationContext,
    ) -> Result<(), ProofBindingError> {
        // Test-only provenance can never pass a production gate.
        if context.environment == ExecutionEnvironment::Production
            || witness.status == CommitStatusLevel::ProductionDurableCommitVerified
        {
            return Err(ProofBindingError::TestWitnessMasqueradesProduction {
                detail: format!(
                    "production gate requires {}, witness carries {}",
                    CommitStatusLevel::ProductionDurableCommitVerified.as_str(),
                    witness.status.as_str()
                ),
            });
        }
        // Staged/availability levels are not commits.
        if !witness.status.is_committed() {
            return Err(ProofBindingError::RecorderAvailableMasqueradesCommit {
                detail: format!(
                    "witness status {} is below a committed state",
                    witness.status.as_str()
                ),
            });
        }
        if self.is_staged_only(&witness.audit_append_identity) {
            return Err(ProofBindingError::RecorderAvailableMasqueradesCommit {
                detail: "append is still STAGED; no commit fact exists".to_string(),
            });
        }
        // The witness must correspond to a queryable fact with the same
        // generation; conflicting/unknown generations fail.
        let Some(fact) = self
            .working
            .facts
            .iter()
            .find(|fact| fact.commit_generation == witness.commit_generation)
        else {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "commit generation is unknown to the commit authority".to_string(),
            });
        };
        if fact.status != CommitStatusLevel::AuditCommittedInModel
            || fact.stream != witness.stream
            || fact.seq != witness.seq
            || fact.record_digest != witness.record_digest
            || fact.audit_append_identity != witness.audit_append_identity
        {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "witness does not match its stored commit fact".to_string(),
            });
        }
        // The witness must match the real stream record.
        if stream.key() != &witness.stream {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "witness belongs to a different audit stream".to_string(),
            });
        }
        let record = Self::record_at(stream, witness.seq)?;
        if record.digest != witness.record_digest {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "witness digest does not match the stream record".to_string(),
            });
        }
        if record.core.idempotency_key != witness.audit_append_identity {
            return Err(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: "witness append identity does not match the record".to_string(),
            });
        }
        // Action-context bindings.
        if context.action_id != witness.action_id {
            return Err(ProofBindingError::WitnessActionMismatch {
                detail: format!(
                    "witness bound to action {} cannot serve {}",
                    witness.action_id, context.action_id
                ),
            });
        }
        if context.exact_intent_digest != witness.exact_intent_digest {
            return Err(ProofBindingError::WitnessActionMismatch {
                detail: "witness intent digest differs from the current intent".to_string(),
            });
        }
        if context.run_id != witness.run_id || context.execution_epoch != witness.execution_epoch {
            return Err(ProofBindingError::WitnessActionMismatch {
                detail: "witness run/epoch differs from the current context".to_string(),
            });
        }
        if context.expected_authority_revision != witness.authority_revision {
            return Err(ProofBindingError::StaleAuthorityRevision {
                detail: "witness authority revision differs from the current revision".to_string(),
            });
        }
        Ok(())
    }

    fn record_at(stream: &AuditStream, seq: AuditSeq) -> Result<&AuditRecord, ProofBindingError> {
        stream
            .records()
            .iter()
            .find(|record| record.envelope.seq == seq)
            .ok_or(ProofBindingError::WitnessStreamSeqDigestMismatch {
                detail: format!("no committed record at seq {} in this stream", seq.raw()),
            })
    }
}

/// Guard: recorder availability / append acceptance cannot be reported as a
/// completed commit.
///
/// # Errors
/// PBV-011 when the observed level is below the committed state.
pub fn require_committed_status(observed: CommitStatusLevel) -> Result<(), ProofBindingError> {
    if observed.is_committed() {
        Ok(())
    } else {
        Err(ProofBindingError::RecorderAvailableMasqueradesCommit {
            detail: format!("level {} is not a completed commit", observed.as_str()),
        })
    }
}

/// Guard: an in-model commit cannot be reported as production durability.
///
/// # Errors
/// PBV-012 on the overstated claim.
pub fn reject_model_commit_as_durable(
    claims_production_durable: bool,
    observed: CommitStatusLevel,
) -> Result<(), ProofBindingError> {
    if claims_production_durable && !observed.is_production_durable() {
        Err(ProofBindingError::ModelCommitMasqueradesDurable {
            detail: format!(
                "level {} cannot be reported as PRODUCTION_DURABLE_COMMIT_VERIFIED",
                observed.as_str()
            ),
        })
    } else {
        Ok(())
    }
}

// A private module that release dependents cannot name (E0603). It holds
// internal fact helpers so the path is genuinely referenced in release.
mod witness_private_support {
    pub(super) fn fact_label() -> &'static str {
        "internal-commit-fact"
    }
}

impl ModelCommitFact {
    /// Internal classification label used by diagnostic projections.
    #[must_use]
    pub fn fact_label(&self) -> &'static str {
        witness_private_support::fact_label()
    }
}

#[cfg(test)]
mod p30_aggregate_tests {
    use super::*;
    use crate::authority_source::TestAuthoritySourceRegistry;
    use crate::commit_binding::VerifiedCommitTarget;
    use crate::commitment_producer::ValidatedAppendIdentity;
    use crate::consumption::{
        PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
        record_material_fingerprint,
    };
    use crate::integrity::frame_hash;
    use crate::precommit::PreCommitActionBinding;
    use crate::precommit_gate::VerifiedPreCommitRecord;
    use crate::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
    use crate::stream::{AuditRecordCore, AuditStreamKey, ProtectedOperation};

    fn object() -> AuthorityObject {
        AuthorityObject {
            evidence_kind: "EffectGrant".to_string(),
            identity_reference: "g1".to_string(),
            source_crate: "af-effect-runtime".to_string(),
            authority_source: "pdp".to_string(),
            revision: 7,
            material_digest_hex: frame_hash("p30w-ref", "g1".as_bytes()).as_hex().to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            grant_scope: "scope-1".to_string(),
            producer: "runtime".to_string(),
            state: AuthorityObjectState::Active,
        }
    }

    fn source(seed: &str) -> TestAuthoritySourceRegistry {
        let mut registry = TestAuthoritySourceRegistry::new(seed);
        let mut snapshot = AuthoritySnapshot::new(1);
        snapshot.register(object());
        registry.publish(snapshot);
        registry
    }

    fn reference() -> crate::evidence::PrimaryEvidenceRef {
        crate::evidence::PrimaryEvidenceRef::new(
            "EffectGrant",
            "af-effect-runtime",
            "g1",
            frame_hash("p30w-ref", "g1".as_bytes()).as_hex(),
        )
        .unwrap()
    }

    struct Committed {
        authority: TestCommitAuthority,
        stream: crate::stream::AuditStream,
        append: String,
        generation: u64,
        key: AuditStreamKey,
    }

    fn committed(seed: &str) -> Committed {
        let append = format!("append-{seed}");
        let key = AuditStreamKey::new("boundary-p30w", seed, "retain-standard").unwrap();
        let mut stream = crate::stream::AuditStream::new(key.clone());
        let source = source(seed);
        let handle = source.issue_handle(None).unwrap();
        let binding = PreCommitActionBinding::new(
            "action-w",
            frame_hash("p30w-intent", seed.as_bytes()),
            "run-h",
            1,
            "scope-1",
            "EXECUTE",
            "resource-1",
            "g1",
            7,
            "policy/p1",
            2,
            &append,
        );
        let identity = ValidatedAppendIdentity::new(&append).unwrap();
        let verified = VerifiedPreCommitRecord::verify(
            &binding,
            &identity,
            "PRE_ACTION_DURABLE",
            "protected:action-w",
            vec![reference()],
        )
        .unwrap();
        // Protected append through the P30 ledger driver.
        let material = record_material_fingerprint(&verified.as_core());
        let permit = crate::stream::ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::PreActionDurable,
            "action-w",
            "test-only:witness",
            &stream.key().identity_material(),
            source.current_revision().raw(),
            &material,
            &handle,
        );
        let context = ProtectedOperationContext::for_test_model(
            &source,
            &handle,
            &stream.key().identity_material(),
            None,
            None,
        )
        .unwrap();
        let core: AuditRecordCore = verified.as_core();
        let canonical_key = core.idempotency_key.clone();
        let request = ProtectedAppendRequest {
            operation: ProtectedOperation::PreActionDurable,
            operation_id: "action-w".to_string(),
            authority_reference: "test-only:witness".to_string(),
            proof_identity: None,
            record: core.clone(),
            expected_head: None,
            run_id: None,
            execution_epoch: None,
            append_identity: canonical_key.clone(),
        };
        // P32: the in-crate test fixture commits through the single aggregate
        // owner and materializes the stream back for the commit-fact setup.
        let mut append_state = crate::protected_transaction::ProtectedAppendState::new(
            stream,
            PermitConsumptionLedger::new(),
        );
        append_state
            .commit("writer-w", &request, &context, &permit, None)
            .unwrap();
        let (committed_stream, _ledger) = append_state.into_parts();
        stream = committed_stream;
        let domain =
            crate::capability::verify_test_permit_domain(&permit, &source, &handle).unwrap();
        let target = VerifiedCommitTarget::verify(
            &stream,
            crate::stream::AuditSeq::first(),
            &verified,
            &binding,
            source.current_revision().raw(),
            "tx-w",
        )
        .unwrap();
        let mut authority = TestCommitAuthority::new();
        authority.accept_append(&canonical_key);
        let model_request = ModelCommitRequest {
            stream: stream.key(),
            seq: crate::stream::AuditSeq::first(),
            audit_append_identity: &canonical_key,
        };
        let receipt = authority
            .commit_authorization_record(
                &stream,
                &model_request,
                &target,
                &domain,
                "tx-w",
                &source,
                &handle,
                None,
            )
            .unwrap();
        Committed {
            authority,
            stream,
            append: canonical_key,
            generation: receipt.commit_generation,
            key,
        }
    }

    #[test]
    fn healthy_protected_commit_passes_integrity_and_protected_witness() {
        let c = committed("healthy");
        c.authority.verify_aggregate_integrity().unwrap();
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "healthy".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let witness = c
            .authority
            .issue_protected_test_witness(&receipt, &binding)
            .unwrap();
        assert_eq!(witness.commit_generation(), c.generation);
    }

    #[test]
    fn cf02_cf11_missing_domain_is_tiv009_and_blocks_witness_tiv013() {
        let mut c = committed("cf02");
        c.authority.simulate_domain_removal(c.generation);
        let error = c.authority.verify_aggregate_integrity().unwrap_err();
        assert_eq!(error.code(), "TIV-009");
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "cf02".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let witness_error = c
            .authority
            .issue_protected_test_witness(&receipt, &binding)
            .unwrap_err();
        assert_eq!(witness_error.code(), "TIV-013");
        assert_eq!(
            c.authority.commit_recovery_view("tx-w").as_str(),
            "RECOVERY_REQUIRED"
        );
    }

    #[test]
    fn cf11_legacy_witness_guard_rejects_domainless_protected_fact() {
        // P31 INV-P31-02: after the capability-domain entry is destroyed, the
        // protected index still records the generation, so the general/legacy
        // witness issuer must apply the same guard as the protected issuer
        // instead of minting a witness (PBV-022). A healthy protected fact
        // keeps its historical ability to witness through the general entry.
        let mut c = committed("cf11");
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "cf11".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        // Healthy protected fact: the legacy issuer still succeeds (WI-11/
        // historical compatibility) and carries no privilege escalation.
        c.authority
            .issue_test_witness(&receipt, &binding)
            .expect("healthy protected fact remains witnessable through the legacy entry");
        // Destroy only the domain plane; the protected index survives.
        c.authority.simulate_domain_removal(c.generation);
        let protected_error = c
            .authority
            .issue_protected_test_witness(&receipt, &binding)
            .unwrap_err();
        assert_eq!(protected_error.code(), "TIV-013");
        let legacy_error = c
            .authority
            .issue_test_witness(&receipt, &binding)
            .unwrap_err();
        assert_eq!(legacy_error.code(), "PBV-022");
        // No new witness admission can follow the rejected issuance.
        assert_eq!(c.authority.facts().len(), 1);
    }

    #[test]
    fn cf12_missing_index_and_domain_still_fail_closes_via_transaction_index() {
        // P31 continuation §4.1: protected-ness must not rely on the
        // protected index alone. After both the protected index and the
        // domain entry are corrupted away, the transaction index still
        // records the generation, so the legacy issuer must fail closed
        // (PBV-022) rather than reclassifying the protected fact as general.
        let mut c = committed("cf12");
        c.authority.simulate_protected_index_removal(
            c.stream.key().identity_material().as_str(),
            1,
            &c.append,
        );
        c.authority.simulate_domain_removal(c.generation);
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "cf12".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let legacy_error = c
            .authority
            .issue_test_witness(&receipt, &binding)
            .expect_err("fail-closed classification must reject via the transaction index");
        assert_eq!(legacy_error.code(), "PBV-022");
        assert_eq!(c.authority.facts().len(), 1);
    }

    #[test]
    fn cf03_missing_protected_index_is_tiv010() {
        let mut c = committed("cf03");
        c.authority.simulate_protected_index_removal(
            c.stream.key().identity_material().as_str(),
            1,
            &c.append,
        );
        let error = c.authority.verify_aggregate_integrity().unwrap_err();
        assert_eq!(error.code(), "TIV-010");
    }

    #[test]
    fn fc01_protected_fact_class_is_protected_and_witnesses() {
        let mut c = committed("fc01");
        assert_eq!(
            c.authority.classify_fact(c.generation),
            CommitFactProtectionClass::Protected
        );
        assert_eq!(
            c.authority.classify_fact(c.generation).as_str(),
            "PROTECTED"
        );
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "fc01".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        // Healthy protected fact keeps its historical witness capability.
        c.authority.issue_test_witness(&receipt, &binding).unwrap();
    }

    #[test]
    fn fc07_unknown_class_after_class_loss_fails_closed_even_with_fact_present() {
        // Triple metadata loss plus authoritative class loss: the fact is still
        // in the log but its class is UNKNOWN. Witness issuance must fail
        // closed (PBV-022) instead of defaulting the protected fact to general.
        let mut c = committed("fc07");
        c.authority.simulate_protected_index_removal(
            c.stream.key().identity_material().as_str(),
            1,
            &c.append,
        );
        c.authority.simulate_domain_removal(c.generation);
        c.authority.simulate_protection_class_loss(c.generation);
        assert_eq!(
            c.authority.classify_fact(c.generation),
            CommitFactProtectionClass::Unknown
        );
        let receipt = ModelCommitReceipt {
            stream: c.key.clone(),
            seq: crate::stream::AuditSeq::first(),
            record_digest: c.authority.facts()[0].record_digest.clone(),
            audit_append_identity: c.append.clone(),
            commit_generation: c.generation,
        };
        let binding = WitnessBindingRequest {
            action_id: "action-w".to_string(),
            exact_intent_digest: frame_hash("p30w-intent", "fc07".as_bytes()),
            authority_proof_reference: "proof-w".to_string(),
            authority_revision: 7,
            run_id: "run-h".to_string(),
            execution_epoch: 1,
        };
        let error = c
            .authority
            .issue_test_witness(&receipt, &binding)
            .expect_err("UNKNOWN class must fail closed");
        assert_eq!(error.code(), "PBV-022");
        // No new witness/admission is produced by the rejected issuance.
        assert_eq!(c.authority.facts().len(), 1);
    }

    #[test]
    fn fc_unknown_generation_classifies_unknown() {
        let authority = TestCommitAuthority::new();
        assert_eq!(
            authority.classify_fact(999),
            CommitFactProtectionClass::Unknown
        );
    }

    #[test]
    fn cf05_cf12_dangling_index_after_fact_removal_is_tiv012() {
        let mut c = committed("cf05");
        c.authority.simulate_fact_removal(c.generation);
        let error = c.authority.verify_aggregate_integrity().unwrap_err();
        assert_eq!(error.code(), "TIV-012");
        assert_eq!(
            c.authority.commit_recovery_view("tx-w").as_str(),
            "SNAPSHOT_INCONSISTENT"
        );
    }

    #[test]
    fn unknown_transaction_recovery_is_outcome_unknown() {
        let c = committed("cf-unknown");
        assert_eq!(
            c.authority.commit_recovery_view("missing-tx").as_str(),
            "OUTCOME_UNKNOWN"
        );
    }
}
