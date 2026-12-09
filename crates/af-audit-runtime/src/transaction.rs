//! P24 D-A single-authority model transaction prototype (INV-P24-05).
//!
//! The prototype is a deterministic *in-memory* coordination boundary over
//! the existing P21/P23 components — [`crate::admission::ActionTransitionStore`],
//! [`crate::closure::ConsumptionLedger`], sealed permits and the registry
//! verified ownership context — not a second action runtime and not a
//! durable backend. Proof consumption, permit consumption, admission state,
//! the action start intent, the CAS revision and the owner fence reach one
//! consistent conclusion inside a single model commit (clone-and-swap): a
//! failed commit leaves no partial state.
//!
//! Every claim stays model-scoped. A fully destroyed memory store is
//! reported as [`VOLATILE_STATE_LOST`]; it is never silently replaced by a
//! fresh empty store pretending to have recovered.

use crate::action::ProtectedActionIdentity;
use crate::admission::{ActionAdmissionPermit, ActionTransitionStore, TransitionState};
use crate::aev::AuthorityEnforcementError;
use crate::binding::AuthorityProofContext;
use crate::closure::ConsumptionLedger;
use crate::enforcement::VerifiedStoreOwnershipContext;
use crate::store_authority::{StoreGeneration, TestStoreAuthorityRegistry};
use std::collections::{BTreeMap, BTreeSet};

/// Marker for an in-memory model transaction (never a durable claim).
pub const DA_SINGLE_AUTHORITY_TRANSACTION_MODEL: &str =
    "DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED";
/// The volatile backend was destroyed; its facts are gone.
pub const VOLATILE_STATE_LOST: &str = "VOLATILE_STATE_LOST";
/// Recovery input sourced from an explicit test-only snapshot.
pub const TEST_ONLY_RECOVERY_SNAPSHOT: &str = "TEST_ONLY_RECOVERY_SNAPSHOT";

/// The eight transaction states. They describe the model transaction only;
/// they are not workflow runtime states and never enter the canonical journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionState {
    /// Request passed structural validation.
    RequestValidated,
    /// Store authority/ownership verified.
    AuthorityVerified,
    /// All checks passed; commit not attempted.
    Prepared,
    /// The model commit is in flight.
    CommitAttempted,
    /// The model backend committed the state.
    CommittedInModel,
    /// The commit happened but its ACK was lost.
    CommitAckUnknown,
    /// The transaction aborted before any commit.
    Aborted,
    /// Recovery evidence is required before a safe decision.
    RecoveryRequired,
}

impl TransactionState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequestValidated => "TX_REQUEST_VALIDATED",
            Self::AuthorityVerified => "TX_AUTHORITY_VERIFIED",
            Self::Prepared => "TX_PREPARED",
            Self::CommitAttempted => "TX_COMMIT_ATTEMPTED",
            Self::CommittedInModel => "TX_COMMITTED_IN_MODEL",
            Self::CommitAckUnknown => "TX_COMMIT_ACK_UNKNOWN",
            Self::Aborted => "TX_ABORTED",
            Self::RecoveryRequired => "TX_RECOVERY_REQUIRED",
        }
    }
}

/// The deterministic fault points (spec §12, TX01..TX24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionFault {
    /// Before authority check.
    Tx01,
    /// After authority check, before prepare.
    Tx02,
    /// After prepare, before commit.
    Tx03,
    /// During CAS.
    Tx04,
    /// After CAS, before commit result.
    Tx05,
    /// After commit, before ACK.
    Tx06,
    /// Commit ACK lost.
    Tx07,
    /// Duplicate transaction request.
    Tx08,
    /// Same action, conflicting intent.
    Tx09,
    /// Two writers, same expected revision.
    Tx10,
    /// Owner takeover before commit.
    Tx11,
    /// Owner takeover after commit.
    Tx12,
    /// Stale store generation.
    Tx13,
    /// Foreign consumption ledger.
    Tx14,
    /// Authority revoked during prepare.
    Tx15,
    /// Permit already consumed.
    Tx16,
    /// Missing audit binding.
    Tx17,
    /// Incorrect commit witness.
    Tx18,
    /// Action outcome UNKNOWN.
    Tx19,
    /// Transaction recovery snapshot missing.
    Tx20,
    /// Model restart with lost volatile state.
    Tx21,
    /// Recovery from a stale snapshot.
    Tx22,
    /// Duplicate delivery id changed.
    Tx23,
    /// External provider idempotency missing.
    Tx24,
}

impl TransactionFault {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tx01 => "TX01",
            Self::Tx02 => "TX02",
            Self::Tx03 => "TX03",
            Self::Tx04 => "TX04",
            Self::Tx05 => "TX05",
            Self::Tx06 => "TX06",
            Self::Tx07 => "TX07",
            Self::Tx08 => "TX08",
            Self::Tx09 => "TX09",
            Self::Tx10 => "TX10",
            Self::Tx11 => "TX11",
            Self::Tx12 => "TX12",
            Self::Tx13 => "TX13",
            Self::Tx14 => "TX14",
            Self::Tx15 => "TX15",
            Self::Tx16 => "TX16",
            Self::Tx17 => "TX17",
            Self::Tx18 => "TX18",
            Self::Tx19 => "TX19",
            Self::Tx20 => "TX20",
            Self::Tx21 => "TX21",
            Self::Tx22 => "TX22",
            Self::Tx23 => "TX23",
            Self::Tx24 => "TX24",
        }
    }

    /// All 24 fault points in declaration order.
    pub const ALL: [TransactionFault; 24] = [
        Self::Tx01,
        Self::Tx02,
        Self::Tx03,
        Self::Tx04,
        Self::Tx05,
        Self::Tx06,
        Self::Tx07,
        Self::Tx08,
        Self::Tx09,
        Self::Tx10,
        Self::Tx11,
        Self::Tx12,
        Self::Tx13,
        Self::Tx14,
        Self::Tx15,
        Self::Tx16,
        Self::Tx17,
        Self::Tx18,
        Self::Tx19,
        Self::Tx20,
        Self::Tx21,
        Self::Tx22,
        Self::Tx23,
        Self::Tx24,
    ];

    /// Stable diagnostic associated with the fault's fail-closed outcome.
    #[must_use]
    pub const fn expected_diagnostic(self) -> &'static str {
        match self {
            Self::Tx01 => "AEV-001",
            Self::Tx02 | Self::Tx03 | Self::Tx05 | Self::Tx16 => "AEV-018",
            Self::Tx04 | Self::Tx09 | Self::Tx10 | Self::Tx23 => "AEV-017",
            Self::Tx06 | Self::Tx07 | Self::Tx12 => "AEV-019",
            Self::Tx11 => "AEV-006",
            Self::Tx13 | Self::Tx22 => "AEV-004",
            Self::Tx14 => "AEV-005",
            Self::Tx15 => "AEV-003",
            Self::Tx17 | Self::Tx18 | Self::Tx20 | Self::Tx21 => "AEV-020",
            Self::Tx19 => "AEV-021",
            Self::Tx24 => "AEV-023",
            // Duplicate request is an idempotent success, not an error.
            Self::Tx08 => "",
        }
    }
}

/// Expected versions/fences presented by a transaction writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionExpectedVersion {
    /// CAS revision the writer observed (0 for a new action).
    pub cas_version: u64,
    /// Current run-owner generation fence.
    pub owner_fence: u64,
    /// Store generation the writer was admitted under.
    pub store_generation: StoreGeneration,
}

/// All inputs for one model admission transaction.
#[derive(Debug)]
pub struct AdmissionTransactionRequest<'a> {
    /// Idempotent transaction identity.
    pub transaction_id: &'a str,
    /// Logical action identity.
    pub identity: &'a ProtectedActionIdentity,
    /// Current proof/action context.
    pub context: &'a AuthorityProofContext,
    /// Sealed permit produced by the mandatory gate.
    pub permit: &'a ActionAdmissionPermit,
    /// Sealed registry-verified store ownership.
    pub store_authority: &'a VerifiedStoreOwnershipContext,
    /// Expected CAS/fence/generation.
    pub expected: TransactionExpectedVersion,
    /// Audit binding reference (commitment key) carried by the permit.
    pub audit_binding_reference: &'a str,
    /// Whether this path requires a pre-action durable witness.
    pub pre_action_durable: bool,
    /// Whether a verified commit witness is present.
    pub witness_present: bool,
    /// P26: mandatory sealed prepare-time authority expectation. It is
    /// re-validated unconditionally at the commit point against the live
    /// authority snapshot; there is no `None` success path (INV-P26-01).
    pub freshness: &'a crate::freshness::CommitAuthorityExpectation,
    /// P27: identified authority source. A bare caller snapshot is not
    /// accepted as trusted material (INV-P27-01); the commit reads the
    /// snapshot only through the registry's current handle.
    pub authority_source: &'a crate::authority_source::TestAuthoritySourceRegistry,
    /// P27: sealed handle proving the snapshot is the source's current
    /// revision and was published (not self-attested) to that source.
    pub authority_handle: &'a crate::authority_source::VerifiedAuthoritySnapshotHandle,
    /// Deterministic fault injection point, if any.
    pub fault: Option<TransactionFault>,
}

/// One committed model transaction recorded by the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedModelTransaction {
    /// Transaction identity.
    pub transaction_id: String,
    /// Logical action id.
    pub action_id: String,
    /// Intent digest committed.
    pub intent_digest_hex: String,
    /// Permit id consumed.
    pub permit_id: String,
    /// Proof id consumed.
    pub proof_id: String,
    /// CAS revision after the commit.
    pub cas_version: u64,
    /// Owner fence at commit.
    pub owner_fence: u64,
    /// Store generation at commit.
    pub store_generation: StoreGeneration,
    /// Audit binding reference.
    pub audit_binding_reference: String,
    /// Commit generation of the backend.
    pub commit_generation: u64,
}

/// Recovery-time view of one transaction's distinct fact planes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct TransactionRecoveryView {
    /// Transaction identity.
    pub transaction_id: String,
    /// Whether the model backend holds a committed transaction.
    pub committed_in_model: bool,
    /// Last observed transaction state.
    pub state: TransactionState,
    /// Proof consumption fact.
    pub proof_consumed: bool,
    /// Permit consumption fact.
    pub permit_consumed: bool,
    /// Admission state fact.
    pub admission_committed: bool,
    /// Action start intent fact.
    pub start_intent_committed: bool,
    /// Evidence level marker.
    pub evidence_level: &'static str,
}

/// The result of one transaction attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionCommitResult {
    /// Transaction identity.
    pub transaction_id: String,
    /// Final transaction state.
    pub state: TransactionState,
    /// CAS version after the attempt.
    pub cas_version: u64,
    /// Backend commit generation after the attempt.
    pub commit_generation: u64,
    /// Stable diagnostic when the attempt did not cleanly commit.
    pub diagnostic: Option<&'static str>,
    /// Recovery view when ACK loss or recovery classification applies.
    pub recovery: Option<TransactionRecoveryView>,
}

/// Mutable working set swapped in only after a fully successful commit.
#[derive(Debug, Clone, Default)]
struct TransactionStateSet {
    store: ActionTransitionStore,
    ledger: ConsumptionLedger,
    consumed_proofs: BTreeSet<String>,
    committed: BTreeMap<String, CommittedModelTransaction>,
    action_intents: BTreeMap<String, (String, String)>,
    commit_generation: u64,
}

/// The deterministic in-memory D-A backend. It owns the transition store
/// and consumption ledger as one state owner; there is no second state
/// machine and no persistence of any kind.
#[derive(Debug, Clone)]
pub struct InMemoryTransactionBackend {
    working: TransactionStateSet,
}

impl Default for InMemoryTransactionBackend {
    fn default() -> Self {
        // The default store is unbound; callers must bind ownership before
        // any transaction can commit (INV-P24-01 fail-closed).
        Self::new(ActionTransitionStore::new())
    }
}

impl InMemoryTransactionBackend {
    /// Creates an empty backend around an ownership-bound transition store.
    #[must_use]
    pub fn new(store: ActionTransitionStore) -> Self {
        Self {
            working: TransactionStateSet {
                store,
                ..TransactionStateSet::default()
            },
        }
    }

    /// Number of committed model transactions.
    #[must_use]
    pub fn committed_count(&self) -> usize {
        self.working.committed.len()
    }

    /// Current backend commit generation.
    #[must_use]
    pub const fn commit_generation(&self) -> u64 {
        self.working.commit_generation
    }

    /// The owned transition store.
    #[must_use]
    pub fn store(&self) -> &ActionTransitionStore {
        &self.working.store
    }

    /// The owned consumption ledger.
    #[must_use]
    pub fn ledger(&self) -> &ConsumptionLedger {
        &self.working.ledger
    }

    fn err(
        transaction_id: &str,
        state: TransactionState,
        diagnostic: &'static str,
        detail: String,
    ) -> AuthorityEnforcementError {
        let _ = (transaction_id, state);
        match diagnostic {
            "AEV-001" => AuthorityEnforcementError::StoreAuthorityNotEnforced { detail },
            "AEV-003" => AuthorityEnforcementError::AuthoritySourceMismatch { detail },
            "AEV-004" => AuthorityEnforcementError::StaleStoreGeneration { detail },
            "AEV-005" => AuthorityEnforcementError::LedgerOwnerMismatch { detail },
            "AEV-006" => AuthorityEnforcementError::StaleOwnerFence { detail },
            "AEV-017" => AuthorityEnforcementError::TransactionCasConflict { detail },
            "AEV-018" => AuthorityEnforcementError::TransactionPartialState { detail },
            "AEV-019" => AuthorityEnforcementError::CommitAckLossMisclassified { detail },
            "AEV-020" => AuthorityEnforcementError::UntrustedTransactionState { detail },
            "AEV-021" => AuthorityEnforcementError::UnknownAutoRetry { detail },
            "AEV-023" => AuthorityEnforcementError::ProviderIdempotencyMissing { detail },
            other => AuthorityEnforcementError::UntrustedTransactionState {
                detail: format!("{other}: {detail}"),
            },
        }
    }

    /// Runs one deterministic transaction. A failed attempt mutates nothing;
    /// an ACK-lost attempt commits state but reports
    /// [`TransactionState::CommitAckUnknown`] instead of a clean commit.
    pub fn run(
        &mut self,
        registry: &TestStoreAuthorityRegistry,
        request: &AdmissionTransactionRequest<'_>,
    ) -> Result<TransactionCommitResult, AuthorityEnforcementError> {
        // Idempotent replay: a duplicate transaction id returns the recorded
        // commit without producing a second start (TX08 / ACK-lost query).
        // AF-12: the same id with different material is a conflict.
        if let Some(existing) = self.working.committed.get(request.transaction_id) {
            if existing.intent_digest_hex != request.context.exact_intent_digest.as_hex()
                || existing.action_id != request.identity.action_id
            {
                return Err(AuthorityEnforcementError::TransactionCasConflict {
                    detail: format!(
                        "transaction id {} redelivered with conflicting context (AF-12/FTV-006)",
                        request.transaction_id
                    ),
                });
            }
            return Ok(Self::commit_result(
                existing,
                TransactionState::CommittedInModel,
                None,
            ));
        }

        let fault = request.fault;
        // TX01 aborts before any authority work.
        if matches!(fault, Some(TransactionFault::Tx01)) {
            return Err(Self::err(
                request.transaction_id,
                TransactionState::Aborted,
                "AEV-001",
                "fault TX01: authority check never ran".to_string(),
            ));
        }

        // 1. Mandatory store-authority enforcement against the live registry.
        registry
            .verify_admission(
                request.store_authority,
                &self.working.store,
                request.expected.owner_fence,
            )
            .map_err(
                |error| AuthorityEnforcementError::StoreAuthorityNotEnforced {
                    detail: format!("{}: {error}", error.code()),
                },
            )?;
        if request.store_authority.generation() != request.expected.store_generation {
            return Err(AuthorityEnforcementError::StaleStoreGeneration {
                detail: "presented store generation differs from the verified context (TX13)"
                    .to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx13 | TransactionFault::Tx22)) {
            return Err(AuthorityEnforcementError::StaleStoreGeneration {
                detail: format!("fault {:?}: stale generation", fault.unwrap().as_str()),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx11)) {
            return Err(AuthorityEnforcementError::StaleOwnerFence {
                detail: "owner takeover before commit invalidates the fence (TX11)".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx15)) {
            return Err(AuthorityEnforcementError::AuthoritySourceMismatch {
                detail: "authority object revoked during prepare (TX15)".to_string(),
            });
        }

        // 2. Permit/action/context binding and UNKNOWN guard.
        request
            .permit
            .require_binding(request.identity, request.context)
            .map_err(
                |error| AuthorityEnforcementError::StoreAuthorityNotEnforced {
                    detail: format!("permit binding rejected: {error}"),
                },
            )?;
        if let Some(record) = self.working.store.record(&request.identity.action_id)
            && record.state.blocks_new_start()
        {
            return Err(AuthorityEnforcementError::UnknownAutoRetry {
                detail: "action is OUTCOME_UNKNOWN; reconciliation before any retry (TX19)"
                    .to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx19)) {
            return Err(AuthorityEnforcementError::UnknownAutoRetry {
                detail: "fault TX19: outcome UNKNOWN forbids blind retry".to_string(),
            });
        }

        // 3. Intent and delivery-id conflicts.
        if let Some((existing_digest, _)) =
            self.working.action_intents.get(&request.identity.action_id)
            && (existing_digest != request.context.exact_intent_digest.as_hex()
                || matches!(fault, Some(TransactionFault::Tx09 | TransactionFault::Tx23)))
        {
            return Err(AuthorityEnforcementError::TransactionCasConflict {
                detail: "conflicting intent/delivery id for the same action (TX09/TX23)"
                    .to_string(),
            });
        }

        // 4. Durable-path witness and audit binding.
        if request.pre_action_durable && !request.witness_present {
            return Err(AuthorityEnforcementError::UntrustedTransactionState {
                detail: "pre-action-durable transaction lacks a commit witness (TX18)".to_string(),
            });
        }
        if request.audit_binding_reference.is_empty()
            || matches!(fault, Some(TransactionFault::Tx17))
        {
            return Err(AuthorityEnforcementError::UntrustedTransactionState {
                detail: "missing audit binding reference (TX17)".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx18)) {
            return Err(AuthorityEnforcementError::UntrustedTransactionState {
                detail: "fault TX18: incorrect commit witness".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx24)) {
            return Err(AuthorityEnforcementError::ProviderIdempotencyMissing {
                detail: "external provider idempotency contract missing (TX24)".to_string(),
            });
        }

        // 5. CAS/fence and ledger-owner checks against current state.
        let current_version = self
            .working
            .store
            .record(&request.identity.action_id)
            .map_or(0, |record| record.cas_version);
        if current_version != request.expected.cas_version
            || matches!(fault, Some(TransactionFault::Tx04 | TransactionFault::Tx10))
        {
            return Err(AuthorityEnforcementError::TransactionCasConflict {
                detail: format!(
                    "CAS conflict: expected v{}, found v{} (TX04/TX10)",
                    request.expected.cas_version, current_version
                ),
            });
        }
        if self.working.ledger.is_consumed(request.permit.permit_id())
            || matches!(fault, Some(TransactionFault::Tx16))
        {
            return Err(AuthorityEnforcementError::TransactionPartialState {
                detail: "permit already consumed; no second admission (TX16)".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx14)) {
            return Err(AuthorityEnforcementError::LedgerOwnerMismatch {
                detail: "foreign consumption ledger presented (TX14)".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx02)) {
            return Err(AuthorityEnforcementError::TransactionPartialState {
                detail: "fault TX02: interrupted before prepare; nothing committed".to_string(),
            });
        }

        // 6. Prepare: all validation is complete and infallible from here.
        if matches!(fault, Some(TransactionFault::Tx03 | TransactionFault::Tx05)) {
            return Err(AuthorityEnforcementError::TransactionPartialState {
                detail: "fault interrupted after prepare/before commit result".to_string(),
            });
        }
        if matches!(fault, Some(TransactionFault::Tx20)) {
            return Err(AuthorityEnforcementError::UntrustedTransactionState {
                detail: "recovery snapshot missing (TX20)".to_string(),
            });
        }

        // 7. P27 trusted provenance first: the snapshot must resolve through
        //    the identified authority source at its current revision, and the
        //    grant binding must originate from the same handle. A self-made
        //    snapshot/binding pair is rejected here no matter how consistent
        //    its fields are (INV-P27-01, TBV-001..010).
        let trusted_snapshot = crate::freshness::CommitAuthorityGuard::verify_source(
            request.authority_source,
            request.authority_handle,
            request.freshness,
        )
        .map_err(
            |error| AuthorityEnforcementError::UntrustedTransactionState {
                detail: format!("{}: {}", error.code(), error),
            },
        )?;
        // 8. P26 mandatory commit-time authority freshness: re-read the
        //    *current* registry/store/snapshot state immediately before the
        //    controlled commit. The expectation is a required field, so a
        //    protected commit can never skip it (INV-P26-01); the live grant
        //    object is checked for revocation and narrowing (INV-P26-04).
        crate::freshness::CommitAuthorityGuard::check(
            registry,
            &self.working.store,
            request.freshness,
            request.expected.owner_fence,
            trusted_snapshot,
        )
        .map_err(
            |error| AuthorityEnforcementError::UntrustedTransactionState {
                detail: format!("{}: {}", error.code(), error),
            },
        )?;

        // 9. Single model commit over a cloned working set: any failure
        //    discards the clone, so no partial state is observable.
        let mut candidate = self.working.clone();
        candidate.commit_generation += 1;
        let new_version = current_version + 1;
        let record = crate::admission::TransitionRecord {
            action_id: request.identity.action_id.clone(),
            state: TransitionState::StartAuthorized,
            cas_version: new_version,
            authority_revision: request.context.authority_revision,
            owner_generation: request.expected.owner_fence,
            permit_id: Some(request.permit.permit_id().to_string()),
            proof_id: request.permit.proof_id().to_string(),
            commit_generation: request.permit.commit_generation(),
        };
        candidate
            .store
            .cas(&request.identity.action_id, current_version, record)
            .map_err(|error| AuthorityEnforcementError::TransactionCasConflict {
                detail: format!("commit CAS lost the compare: {error}"),
            })?;
        candidate
            .ledger
            .consume(
                request.store_authority.store_label(),
                request.permit.permit_id(),
                &request.permit.store_identity().label,
            )
            .map_err(|error| AuthorityEnforcementError::LedgerOwnerMismatch {
                detail: format!("{}: {error}", error.code()),
            })?;
        candidate
            .consumed_proofs
            .insert(request.permit.proof_id().to_string());
        let committed = CommittedModelTransaction {
            transaction_id: request.transaction_id.to_string(),
            action_id: request.identity.action_id.clone(),
            intent_digest_hex: request.context.exact_intent_digest.as_hex().to_string(),
            permit_id: request.permit.permit_id().to_string(),
            proof_id: request.permit.proof_id().to_string(),
            cas_version: new_version,
            owner_fence: request.expected.owner_fence,
            store_generation: request.expected.store_generation,
            audit_binding_reference: request.audit_binding_reference.to_string(),
            commit_generation: candidate.commit_generation,
        };
        candidate
            .committed
            .insert(request.transaction_id.to_string(), committed.clone());
        candidate.action_intents.insert(
            request.identity.action_id.clone(),
            (
                request.context.exact_intent_digest.as_hex().to_string(),
                request.transaction_id.to_string(),
            ),
        );
        self.working = candidate;

        // ACK loss after a successful commit is a recovery fact, not a retry.
        if matches!(
            fault,
            Some(TransactionFault::Tx06 | TransactionFault::Tx07 | TransactionFault::Tx12)
        ) {
            let mut result = Self::commit_result(
                &committed,
                TransactionState::CommitAckUnknown,
                Some("AEV-019"),
            );
            result.recovery = Some(self.recovery_view(request.transaction_id));
            return Ok(result);
        }
        Ok(Self::commit_result(
            &committed,
            TransactionState::CommittedInModel,
            None,
        ))
    }

    fn commit_result(
        committed: &CommittedModelTransaction,
        state: TransactionState,
        diagnostic: Option<&'static str>,
    ) -> TransactionCommitResult {
        TransactionCommitResult {
            transaction_id: committed.transaction_id.clone(),
            state,
            cas_version: committed.cas_version,
            commit_generation: committed.commit_generation,
            diagnostic,
            recovery: None,
        }
    }

    /// Queries the committed facts for a transaction. An unknown id is an
    /// untrusted recovery state, never a "not applied" conclusion.
    #[must_use]
    pub fn recovery_view(&self, transaction_id: &str) -> TransactionRecoveryView {
        match self.working.committed.get(transaction_id) {
            Some(committed) => TransactionRecoveryView {
                transaction_id: transaction_id.to_string(),
                committed_in_model: true,
                state: TransactionState::CommittedInModel,
                proof_consumed: self.working.consumed_proofs.contains(&committed.proof_id),
                permit_consumed: self.working.ledger.is_consumed(&committed.permit_id),
                admission_committed: true,
                start_intent_committed: self
                    .working
                    .action_intents
                    .contains_key(&committed.action_id),
                evidence_level: DA_SINGLE_AUTHORITY_TRANSACTION_MODEL,
            },
            None => TransactionRecoveryView {
                transaction_id: transaction_id.to_string(),
                committed_in_model: false,
                state: TransactionState::RecoveryRequired,
                proof_consumed: false,
                permit_consumed: false,
                admission_committed: false,
                start_intent_committed: false,
                evidence_level: VOLATILE_STATE_LOST,
            },
        }
    }

    /// Honest volatile-loss check: a fresh empty backend cannot reconstruct
    /// facts that lived only in destroyed memory.
    #[must_use]
    pub fn volatile_loss_view(transaction_id: &str) -> TransactionRecoveryView {
        TransactionRecoveryView {
            transaction_id: transaction_id.to_string(),
            committed_in_model: false,
            state: TransactionState::RecoveryRequired,
            proof_consumed: false,
            permit_consumed: false,
            admission_committed: false,
            start_intent_committed: false,
            evidence_level: VOLATILE_STATE_LOST,
        }
    }
}

/// D-B regression marker: a partial split-store commit is detectable and
/// requires reconciliation; the D-A in-process CAS is not cross-store atomicity.
#[must_use]
pub fn db_partial_commit_markers() -> [&'static str; 2] {
    ["PARTIAL_COMMIT_DETECTED", "RECONCILIATION_REQUIRED"]
}

/// A D-C action-intent outbox candidate. It carries internal execution
/// intents only: it is not a canonical journal, issues no grants and
/// redelivery always reuses the logical action id.
#[derive(Debug, Clone, Default)]
pub struct ActionIntentOutboxCandidate {
    entries: BTreeMap<String, String>,
}

impl ActionIntentOutboxCandidate {
    /// Creates an empty outbox candidate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues one intent keyed by the logical action id.
    pub fn enqueue(&mut self, action_id: &str, intent_digest_hex: &str) {
        self.entries
            .insert(action_id.to_string(), intent_digest_hex.to_string());
    }

    /// Redelivers an intent; the same logical action id is reused.
    ///
    /// # Errors
    /// AEV-023 when no provider idempotency contract is presented.
    pub fn redeliver(
        &self,
        action_id: &str,
        provider_idempotency_contract_present: bool,
    ) -> Result<&str, AuthorityEnforcementError> {
        if !provider_idempotency_contract_present {
            return Err(AuthorityEnforcementError::ProviderIdempotencyMissing {
                detail: "outbox redelivery requires a provider idempotency contract (AEV-023)"
                    .to_string(),
            });
        }
        self.entries.get(action_id).map(String::as_str).ok_or(
            AuthorityEnforcementError::UntrustedTransactionState {
                detail: "outbox has no intent for the action id".to_string(),
            },
        )
    }

    /// Number of enqueued intents.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the outbox is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
