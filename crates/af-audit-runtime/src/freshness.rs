//! P26 mandatory commit freshness and grant/policy authority
//! (INV-P26-01, INV-P26-04).
//!
//! A prepare-time verification cannot authorize a later commit by itself.
//! Every protected transaction carries a sealed
//! [`CommitAuthorityExpectation`] whose construction requires an explicit
//! grant/policy authority binding. Immediately before the single model
//! commit, [`CommitAuthorityGuard::check`] re-reads the *current* registry,
//! transition store AND authority snapshot, then compares revisions,
//! generation, fence, ledger owner, CAS version and the live grant object
//! state. A single mismatch fails closed and no consumption state mutates.

use crate::admission::ActionTransitionStore;
use crate::authority_source::{
    AuthorityProvenanceLevel, TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle,
};
use crate::ecv::ExecutionClosureError;
use crate::resolver::{AuthorityObjectState, AuthoritySnapshot};
use crate::store_authority::{StoreGeneration, TestStoreAuthorityRegistry};
use crate::tbv::TrustedBoundaryError;

/// The three distinct facts around one protected commit. A prepare proof
/// can never be presented as a commit proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitFreshnessStage {
    /// Prepare-time authority verified against expected revisions.
    PrepareAuthorityVerified,
    /// Current authority re-validated at the commit point.
    CommitAuthorityVerified,
    /// The model state was swapped in as one controlled commit.
    CommitStateCommittedInModel,
}

impl CommitFreshnessStage {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrepareAuthorityVerified => "PREPARE_AUTHORITY_VERIFIED",
            Self::CommitAuthorityVerified => "COMMIT_AUTHORITY_VERIFIED",
            Self::CommitStateCommittedInModel => "COMMIT_STATE_COMMITTED_IN_MODEL",
        }
    }
}

/// P26: the grant/policy object a commit is authorized by. The binding is
/// mandatory: a protected commit cannot omit its authority source.
///
/// P27 closure (INV-P27-01): the fields are no longer writable through a
/// struct literal. A binding that may back a protected commit must be built
/// with [`Self::for_trusted_source`] from a registry-issued handle;
/// [`Self::untrusted_caller_supplied`] exists so negative tests can still
/// represent self-attested material, which the source guard rejects with
/// TBV-001 before any commit work runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantAuthorityBinding {
    /// Evidence kind of the authoritative object.
    pub(crate) evidence_kind: String,
    /// Stable identity of the grant/policy object.
    pub(crate) object_identity: String,
    /// Object revision observed at prepare.
    pub(crate) object_revision: u64,
    /// Scope the object must authorize.
    pub(crate) required_scope: String,
    /// Snapshot revision the caller holds.
    pub(crate) snapshot_revision: u64,
    /// P27: provenance level of the snapshot that backs this binding.
    pub(crate) provenance: AuthorityProvenanceLevel,
}

impl GrantAuthorityBinding {
    /// Builds a binding backed by a trusted, current authority-source handle.
    /// The snapshot revision is taken from the handle, never from a
    /// caller-supplied number.
    #[must_use]
    pub fn for_trusted_source(
        handle: &VerifiedAuthoritySnapshotHandle,
        evidence_kind: &str,
        object_identity: &str,
        object_revision: u64,
        required_scope: &str,
    ) -> Self {
        Self {
            evidence_kind: evidence_kind.to_string(),
            object_identity: object_identity.to_string(),
            object_revision,
            required_scope: required_scope.to_string(),
            snapshot_revision: handle.source_revision().raw(),
            provenance: AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified,
        }
    }

    /// Builds explicitly untrusted, caller-supplied binding material. It can
    /// never satisfy the trusted-source guard; use it only for negative
    /// tests of self-attestation (AS-01..AS-04, TBV-001/002).
    #[must_use]
    pub fn untrusted_caller_supplied(
        evidence_kind: &str,
        object_identity: &str,
        object_revision: u64,
        required_scope: &str,
        snapshot_revision: u64,
    ) -> Self {
        Self {
            evidence_kind: evidence_kind.to_string(),
            object_identity: object_identity.to_string(),
            object_revision,
            required_scope: required_scope.to_string(),
            snapshot_revision,
            provenance: AuthorityProvenanceLevel::CallerSuppliedSnapshot,
        }
    }

    /// Evidence kind of the bound object.
    #[must_use]
    pub fn evidence_kind(&self) -> &str {
        &self.evidence_kind
    }
    /// Stable identity of the bound object.
    #[must_use]
    pub fn object_identity(&self) -> &str {
        &self.object_identity
    }
    /// Object revision observed at prepare.
    #[must_use]
    pub const fn object_revision(&self) -> u64 {
        self.object_revision
    }
    /// Scope the object must authorize.
    #[must_use]
    pub fn required_scope(&self) -> &str {
        &self.required_scope
    }
    /// Snapshot revision the binding references.
    #[must_use]
    pub const fn snapshot_revision(&self) -> u64 {
        self.snapshot_revision
    }
    /// Provenance level of the backing snapshot.
    #[must_use]
    pub const fn provenance(&self) -> AuthorityProvenanceLevel {
        self.provenance
    }
}

/// Sealed expectation binding every authoritative version a commit relies
/// on. Private fields: callers construct it through
/// [`CommitAuthorityExpectation::for_context`] from a current registry
/// context and an explicit grant binding, so an expectation cannot be
/// forged with arbitrary revisions and cannot omit its grant source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitAuthorityExpectation {
    instance_identity_hex: String,
    authority_revision: u64,
    store_generation: StoreGeneration,
    ledger_owner_id: String,
    run_id: String,
    execution_epoch: u64,
    owner_fence: u64,
    action_id: String,
    exact_intent_hex: String,
    authority_proof_reference: String,
    policy_grant_reference: String,
    expected_transaction_revision: u64,
    grant: GrantAuthorityBinding,
}

impl CommitAuthorityExpectation {
    /// Builds an expectation from a current ownership context, the
    /// transaction's identifying material and a mandatory grant binding.
    /// The registry is read live, so the bound authority revision is the
    /// current one at prepare time.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn for_context(
        registry: &TestStoreAuthorityRegistry,
        context: &crate::enforcement::VerifiedStoreOwnershipContext,
        run_id: &str,
        execution_epoch: u64,
        action_id: &str,
        exact_intent_hex: &str,
        authority_proof_reference: &str,
        policy_grant_reference: &str,
        expected_transaction_revision: u64,
        grant: GrantAuthorityBinding,
    ) -> Self {
        Self {
            instance_identity_hex: context.instance_identity_hex().to_string(),
            authority_revision: registry.authority_revision(),
            store_generation: context.generation(),
            ledger_owner_id: context.ledger_owner_id().to_string(),
            run_id: run_id.to_string(),
            execution_epoch,
            owner_fence: context.owner_fence(),
            action_id: action_id.to_string(),
            exact_intent_hex: exact_intent_hex.to_string(),
            authority_proof_reference: authority_proof_reference.to_string(),
            policy_grant_reference: policy_grant_reference.to_string(),
            expected_transaction_revision,
            grant,
        }
    }

    /// Bound store instance identity.
    #[must_use]
    pub fn instance_identity_hex(&self) -> &str {
        &self.instance_identity_hex
    }
    /// Authority revision observed at prepare.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
    /// Bound store generation.
    #[must_use]
    pub const fn store_generation(&self) -> StoreGeneration {
        self.store_generation
    }
    /// Bound ledger owner.
    #[must_use]
    pub fn ledger_owner_id(&self) -> &str {
        &self.ledger_owner_id
    }
    /// Bound run id.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    /// Bound execution epoch.
    #[must_use]
    pub const fn execution_epoch(&self) -> u64 {
        self.execution_epoch
    }
    /// Bound owner fence.
    #[must_use]
    pub const fn owner_fence(&self) -> u64 {
        self.owner_fence
    }
    /// Bound action id.
    #[must_use]
    pub fn action_id(&self) -> &str {
        &self.action_id
    }
    /// Bound exact intent digest.
    #[must_use]
    pub fn exact_intent_hex(&self) -> &str {
        &self.exact_intent_hex
    }
    /// Bound authority proof reference.
    #[must_use]
    pub fn authority_proof_reference(&self) -> &str {
        &self.authority_proof_reference
    }
    /// Bound policy/grant reference.
    #[must_use]
    pub fn policy_grant_reference(&self) -> &str {
        &self.policy_grant_reference
    }
    /// Expected transaction (CAS) revision.
    #[must_use]
    pub const fn expected_transaction_revision(&self) -> u64 {
        self.expected_transaction_revision
    }
    /// Mandatory grant/policy authority binding.
    #[must_use]
    pub fn grant(&self) -> &GrantAuthorityBinding {
        &self.grant
    }
}

/// Current authoritative versions observed immediately before commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityVersionSnapshot {
    /// Registry authority revision at the commit point.
    pub authority_revision: u64,
    /// Current store generation.
    pub store_generation: StoreGeneration,
    /// Current ledger owner id.
    pub ledger_owner_id: String,
    /// Current run-owner fence.
    pub owner_fence: u64,
    /// Current CAS revision of the action track (0 when absent).
    pub current_transaction_revision: u64,
    /// Resolved grant object state at commit.
    pub grant_state: AuthorityObjectState,
}

/// The verdict returned by a successful freshness check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitFreshnessVerdict {
    /// Always the commit-verified stage on success.
    pub stage: CommitFreshnessStage,
    /// The snapshot the expectation was compared against.
    pub observed: AuthorityVersionSnapshot,
}

/// Stateless guard re-validating a prepare-time expectation against the
/// current registry, store and authority snapshot at the commit point.
pub struct CommitAuthorityGuard;

impl CommitAuthorityGuard {
    /// P27 trusted-provenance gate (INV-P27-01). Resolves the snapshot
    /// through the identified authority source and proves the expectation's
    /// grant binding was minted from the same current source revision. A
    /// bare caller snapshot, a stale handle, a foreign registry or a
    /// self-attested binding all fail closed before the P26 freshness
    /// checks run. The returned reference is the only snapshot the commit
    /// path is allowed to read.
    ///
    /// # Errors
    /// TBV-001/003/005/006/008/010 with stable codes for each provenance gap.
    pub fn verify_source<'a>(
        source: &'a TestAuthoritySourceRegistry,
        handle: &VerifiedAuthoritySnapshotHandle,
        expectation: &CommitAuthorityExpectation,
    ) -> Result<&'a AuthoritySnapshot, TrustedBoundaryError> {
        let snapshot = source.resolve_current(handle)?;
        source.verify_store_binding(handle, expectation.instance_identity_hex())?;
        let grant = expectation.grant();
        if grant.provenance() != AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified {
            return Err(TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
                detail: format!(
                    "grant binding provenance is {}; only CURRENT_AUTHORITY_REVISION_VERIFIED \
                     can back a protected commit (TBV-001)",
                    grant.provenance().as_str()
                ),
            });
        }
        if grant.snapshot_revision() != handle.source_revision().raw() {
            return Err(TrustedBoundaryError::CurrentRevisionAdvanced {
                detail: format!(
                    "binding snapshot revision {} differs from current source {} (TBV-008)",
                    grant.snapshot_revision(),
                    handle.source_revision().raw()
                ),
            });
        }
        if snapshot.revision != handle.source_revision().raw() {
            return Err(TrustedBoundaryError::SourceIdentityChanged {
                detail: format!(
                    "published snapshot revision {} differs from handle {} (TBV-009)",
                    snapshot.revision,
                    handle.source_revision().raw()
                ),
            });
        }
        Ok(snapshot)
    }
}

impl CommitAuthorityGuard {
    /// Reads current authoritative state and compares every bound version,
    /// including the live grant/policy object (INV-P26-04).
    ///
    /// # Errors
    /// ECV-002..ECV-010 with stable codes for each mismatch or missing source.
    pub fn check(
        registry: &TestStoreAuthorityRegistry,
        store: &ActionTransitionStore,
        expectation: &CommitAuthorityExpectation,
        current_fence: u64,
        snapshot: &AuthoritySnapshot,
    ) -> Result<CommitFreshnessVerdict, ExecutionClosureError> {
        // The registry current owner is the authoritative source; a missing
        // entry means the ownership token was superseded.
        let Some(current) = registry.current_ownership(expectation.instance_identity_hex()) else {
            return Err(ExecutionClosureError::LedgerOwnerMismatch {
                detail: "no current registry ownership for the expected instance (AF-11)"
                    .to_string(),
            });
        };
        let Some(view) = store.ownership_view() else {
            return Err(ExecutionClosureError::LedgerOwnerMismatch {
                detail: "transition store lost its registry ownership view (AF-11)".to_string(),
            });
        };
        // Store generation freshness.
        if current.generation != expectation.store_generation() {
            return Err(ExecutionClosureError::StaleAuthorityRevision {
                detail: format!(
                    "store generation changed: expected {} current {} (AF-02)",
                    expectation.store_generation().raw(),
                    current.generation.raw()
                ),
            });
        }
        // Ledger owner freshness.
        if current.ledger_owner_id != expectation.ledger_owner_id() {
            return Err(ExecutionClosureError::LedgerOwnerMismatch {
                detail: format!(
                    "ledger owner changed: expected {} current {} (AF-04)",
                    expectation.ledger_owner_id(),
                    current.ledger_owner_id
                ),
            });
        }
        if view.generation() != current.generation
            || view.ledger_owner_id() != current.ledger_owner_id
        {
            return Err(ExecutionClosureError::LedgerOwnerMismatch {
                detail: "store ownership view is superseded by registry ownership (AF-11)"
                    .to_string(),
            });
        }
        // Run-owner fence freshness.
        if current_fence != expectation.owner_fence() {
            return Err(ExecutionClosureError::StaleOwnerFence {
                detail: format!(
                    "owner fence changed: expected {} current {} (AF-03)",
                    expectation.owner_fence(),
                    current_fence
                ),
            });
        }
        // CAS revision freshness against the live track.
        let current_revision = store
            .record(expectation.action_id())
            .map_or(0, |record| record.cas_version);
        if current_revision != expectation.expected_transaction_revision() {
            return Err(ExecutionClosureError::CasRevisionConflict {
                detail: format!(
                    "CAS revision conflict: expected {} current {} (AF-09)",
                    expectation.expected_transaction_revision(),
                    current_revision
                ),
            });
        }
        // Registry authority revision freshness.
        if current.authority_revision != expectation.authority_revision()
            || registry.authority_revision() != expectation.authority_revision()
        {
            return Err(ExecutionClosureError::StaleAuthorityRevision {
                detail: format!(
                    "authority revision {} stale vs current {} (AF-01)",
                    expectation.authority_revision(),
                    registry.authority_revision()
                ),
            });
        }
        // INV-P26-04: live grant/policy object authority.
        let grant = expectation.grant();
        if snapshot.revision != grant.snapshot_revision {
            return Err(ExecutionClosureError::BlockedMissingAuthoritySource {
                detail: format!(
                    "snapshot revision {} differs from bound {} (missing authority source)",
                    snapshot.revision, grant.snapshot_revision
                ),
            });
        }
        let Some(object) = snapshot.object(&grant.evidence_kind, &grant.object_identity) else {
            return Err(ExecutionClosureError::GrantPolicySourceMissing {
                detail: format!(
                    "grant object {}:{} not present in the authority snapshot",
                    grant.evidence_kind, grant.object_identity
                ),
            });
        };
        match object.state {
            AuthorityObjectState::Revoked => {
                return Err(ExecutionClosureError::GrantRevokedAtCommit {
                    detail: format!(
                        "grant {} was revoked before commit (AF-05/AF-10)",
                        grant.object_identity
                    ),
                });
            }
            AuthorityObjectState::Expired => {
                return Err(ExecutionClosureError::PolicyNarrowedAtCommit {
                    detail: format!("grant {} expired before commit", grant.object_identity),
                });
            }
            AuthorityObjectState::Active => {}
        }
        if object.revision != grant.object_revision {
            return Err(ExecutionClosureError::StaleAuthorityRevision {
                detail: format!(
                    "grant object revision changed: expected {} current {}",
                    grant.object_revision, object.revision
                ),
            });
        }
        if object.grant_scope != grant.required_scope {
            return Err(ExecutionClosureError::PolicyNarrowedAtCommit {
                detail: format!(
                    "policy scope narrowed: required {} current {} (AF-06)",
                    grant.required_scope, object.grant_scope
                ),
            });
        }
        Ok(CommitFreshnessVerdict {
            stage: CommitFreshnessStage::CommitAuthorityVerified,
            observed: AuthorityVersionSnapshot {
                authority_revision: registry.authority_revision(),
                store_generation: view.generation(),
                ledger_owner_id: view.ledger_owner_id().to_string(),
                owner_fence: current_fence,
                current_transaction_revision: current_revision,
                grant_state: object.state,
            },
        })
    }
}

/// Deterministic prepare→commit authority change faults (spec §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityFreshnessFault {
    /// AF-01: authority revision increases after prepare.
    Af01Revision,
    /// AF-02: store generation changes after prepare.
    Af02Generation,
    /// AF-03: owner takeover after prepare.
    Af03Takeover,
    /// AF-04: ledger owner changes after prepare.
    Af04LedgerOwner,
    /// AF-05: grant revoked after prepare.
    Af05GrantRevoked,
    /// AF-06: policy narrowed after prepare.
    Af06PolicyNarrowed,
    /// AF-07: action intent changes after prepare.
    Af07IntentChanged,
    /// AF-08: pre-commit binding changes after prepare.
    Af08BindingChanged,
    /// AF-09: CAS revision advanced by another writer.
    Af09CasAdvanced,
    /// AF-10: evidence object revoked after prepare.
    Af10EvidenceRevoked,
    /// AF-11: ownership token superseded.
    Af11TokenSuperseded,
    /// AF-12: same transaction id with different context.
    Af12RedeliveryConflict,
}

impl AuthorityFreshnessFault {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Af01Revision => "AF-01",
            Self::Af02Generation => "AF-02",
            Self::Af03Takeover => "AF-03",
            Self::Af04LedgerOwner => "AF-04",
            Self::Af05GrantRevoked => "AF-05",
            Self::Af06PolicyNarrowed => "AF-06",
            Self::Af07IntentChanged => "AF-07",
            Self::Af08BindingChanged => "AF-08",
            Self::Af09CasAdvanced => "AF-09",
            Self::Af10EvidenceRevoked => "AF-10",
            Self::Af11TokenSuperseded => "AF-11",
            Self::Af12RedeliveryConflict => "AF-12",
        }
    }

    /// Stable FTV diagnostic for the fail-closed outcome (P25 frozen
    /// vocabulary). Multiple AF faults may share a diagnostic family when
    /// they invalidate the same authority dimension.
    #[must_use]
    #[allow(clippy::match_same_arms)]
    pub const fn expected_diagnostic(self) -> &'static str {
        match self {
            Self::Af01Revision => "FTV-001",
            Self::Af02Generation => "FTV-002",
            Self::Af03Takeover => "FTV-003",
            Self::Af04LedgerOwner => "FTV-004",
            Self::Af05GrantRevoked | Self::Af10EvidenceRevoked => "FTV-005",
            Self::Af06PolicyNarrowed => "FTV-005",
            Self::Af07IntentChanged | Self::Af12RedeliveryConflict => "FTV-006",
            Self::Af08BindingChanged => "FTV-018",
            Self::Af09CasAdvanced => "FTV-007",
            Self::Af11TokenSuperseded => "FTV-008",
        }
    }

    /// P26 execution-closure diagnostic. The guard returns
    /// [`crate::ecv::ExecutionClosureError`] at the commit point; this maps
    /// each AF fault onto the closure vocabulary without changing the P25
    /// FTV mapping above.
    #[must_use]
    #[allow(clippy::match_same_arms)]
    pub const fn expected_ecv_diagnostic(self) -> &'static str {
        match self {
            Self::Af01Revision | Self::Af02Generation => "ECV-002",
            Self::Af03Takeover => "ECV-003",
            Self::Af04LedgerOwner | Self::Af11TokenSuperseded => "ECV-005",
            Self::Af05GrantRevoked | Self::Af10EvidenceRevoked => "ECV-008",
            Self::Af06PolicyNarrowed => "ECV-009",
            Self::Af07IntentChanged | Self::Af12RedeliveryConflict => "ECV-006",
            Self::Af08BindingChanged => "ECV-016",
            Self::Af09CasAdvanced => "ECV-004",
        }
    }
}
