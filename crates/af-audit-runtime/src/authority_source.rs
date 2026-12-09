//! P27 trusted authority source provenance (INV-P27-01).
//!
//! A caller-constructed [`crate::resolver::AuthoritySnapshot`] is material,
//! not authority: its revision, objects and state are all self-attested, and
//! field equality between a self-made snapshot and a self-made binding proves
//! nothing (`SELF_CONSISTENT != AUTHORITATIVE`). This module adds the
//! TEST_ONLY [`TestAuthoritySourceRegistry`]: snapshots must be *published*
//! to the registry, which owns a monotonic source revision and is the only
//! mint for a sealed [`VerifiedAuthoritySnapshotHandle`]. A protected commit
//! can only read authority state through a current handle, so a stale clone,
//! a foreign registry or a self-bumped revision all fail closed before the
//! existing freshness/grant checks run.
//!
//! There is deliberately no production authority root: the uninhabited
//! [`ProductionAuthorityRoot`] marker has no constructor and every attempt to
//! claim production provenance returns TBV-007.

use crate::integrity::frame_hash;
use crate::resolver::AuthoritySnapshot;
use crate::tbv::TrustedBoundaryError;
use std::collections::{BTreeMap, BTreeSet};

/// Fixed provenance marker for registry-minted authority.
pub const TEST_ONLY_AUTHORITY_SOURCE: &str = "TEST_ONLY_AUTHORITY_SOURCE";

/// The four authority-source levels (spec §4.2). Only the final level may
/// back a protected commit, and only inside the TEST_ONLY model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuthorityProvenanceLevel {
    /// Raw caller-supplied snapshot; untrusted material.
    CallerSuppliedSnapshot,
    /// The snapshot is internally self-consistent but unregistered.
    SnapshotSelfConsistent,
    /// The snapshot was resolved from the test authority source.
    TestAuthoritySourceResolved,
    /// The resolved snapshot is also the registry's current revision.
    CurrentAuthorityRevisionVerified,
}

impl AuthorityProvenanceLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CallerSuppliedSnapshot => "CALLER_SUPPLIED_SNAPSHOT",
            Self::SnapshotSelfConsistent => "SNAPSHOT_SELF_CONSISTENT",
            Self::TestAuthoritySourceResolved => "TEST_AUTHORITY_SOURCE_RESOLVED",
            Self::CurrentAuthorityRevisionVerified => "CURRENT_AUTHORITY_REVISION_VERIFIED",
        }
    }

    /// Whether this level may authorize a protected commit.
    #[must_use]
    pub const fn is_commit_authoritative(self) -> bool {
        matches!(self, Self::CurrentAuthorityRevisionVerified)
    }
}

/// Sealed identity of one authority source registry. Private inner value:
/// only a registry can name itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AuthoritySourceIdentity(String);

impl AuthoritySourceIdentity {
    /// Identity text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Sealed source revision. Private tuple value: callers cannot advance the
/// authority revision themselves; only [`TestAuthoritySourceRegistry::publish`]
/// mints a new revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AuthoritySourceRevision(u64);

impl AuthoritySourceRevision {
    /// Numeric revision.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// A sealed handle proving a snapshot was resolved from one identified
/// authority source at one source revision. No public constructor: only
/// [`TestAuthoritySourceRegistry::issue_handle`] can mint one. The handle is
/// an owned, non-`Clone` value: it can be held across later publishes, which
/// lets the registry prove at resolution time that the held revision is
/// stale (TBV-005). Trust still comes from the live registry on every
/// resolve, never from the handle value alone.
#[derive(Debug, PartialEq, Eq)]
pub struct VerifiedAuthoritySnapshotHandle {
    source_identity: AuthoritySourceIdentity,
    revision: AuthoritySourceRevision,
    bound_store_instance: Option<String>,
    provenance: &'static str,
}

impl VerifiedAuthoritySnapshotHandle {
    /// Authority source that minted the handle.
    #[must_use]
    pub fn source_identity(&self) -> &AuthoritySourceIdentity {
        &self.source_identity
    }

    /// Source revision captured at issuance.
    #[must_use]
    pub const fn source_revision(&self) -> AuthoritySourceRevision {
        self.revision
    }

    /// Store instance the handle was bound to, if any.
    #[must_use]
    pub fn bound_store_instance(&self) -> Option<&str> {
        self.bound_store_instance.as_deref()
    }

    /// Fixed test-only provenance marker.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }
}

/// The verdict of one authority-source resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthoritySourceVerdict {
    /// Reached provenance level.
    pub level: AuthorityProvenanceLevel,
    /// Source identity, when resolved.
    pub source_identity: Option<String>,
    /// Current source revision, when resolved.
    pub current_revision: Option<u64>,
    /// Stable error code on a fail-closed path.
    pub error_code: Option<&'static str>,
    /// Human-readable reason.
    pub reason: String,
}

/// Sealed evidence that one revision was observed as *current* through a
/// live registry resolution at a specific commit point (P30 INV-P30-03).
/// Private fields and no public constructor: only
/// [`TestAuthoritySourceRegistry::resolve_current_revision`] can mint one,
/// so a caller cannot turn two self-supplied numbers into a current-revision
/// verdict. The value is test-model evidence only; it is never a production
/// authority root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentAuthorityRevision {
    source_identity: AuthoritySourceIdentity,
    revision: u64,
    marker: &'static str,
}

impl CurrentAuthorityRevision {
    /// Identity of the registry that resolved this revision.
    #[must_use]
    pub fn source_identity(&self) -> &AuthoritySourceIdentity {
        &self.source_identity
    }

    /// Numeric revision observed as current.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Fixed provenance marker.
    #[must_use]
    pub const fn marker(&self) -> &'static str {
        self.marker
    }
}

/// Uninhabited production authority root marker. Because the enum has no
/// variants, no value of this type can ever exist in any build: a production
/// trust root is structurally unrepresentable, not merely rejected at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionAuthorityRoot {}

impl ProductionAuthorityRoot {
    /// The only "constructor" always fails; it exists so call sites can name
    /// the blocked production path and receive a stable diagnostic.
    ///
    /// # Errors
    /// TBV-007 always.
    pub fn claim() -> Result<Self, TrustedBoundaryError> {
        Err(TrustedBoundaryError::ProductionAuthorityRootUnreachable {
            detail: "no production authority root exists in this workspace (TBV-007)".to_string(),
        })
    }
}

/// Deterministic, test-only authority source registry. It owns the published
/// snapshot sequence and the monotonic source revision; every protected
/// commit resolves its authority through a current handle from one registry.
/// Re-publishing (e.g. with a revoked object) advances the revision and
/// invalidates every previously issued handle.
#[derive(Debug)]
pub struct TestAuthoritySourceRegistry {
    identity: AuthoritySourceIdentity,
    current_revision: u64,
    snapshots: BTreeMap<u64, AuthoritySnapshot>,
    bound_store_instances: BTreeSet<String>,
}

impl Default for TestAuthoritySourceRegistry {
    fn default() -> Self {
        Self::new("default-authority-source")
    }
}

impl TestAuthoritySourceRegistry {
    /// Creates an empty registry with a deterministic identity derived from
    /// the supplied seed (no randomness, two registries with different seeds
    /// always get distinct identities).
    #[must_use]
    pub fn new(seed: &str) -> Self {
        let identity = frame_hash(
            "af-audit-runtime/authority-source-identity/1-draft",
            format!("authority-source:{seed}").as_bytes(),
        )
        .as_hex()
        .to_string();
        Self {
            identity: AuthoritySourceIdentity(identity),
            current_revision: 0,
            snapshots: BTreeMap::new(),
            bound_store_instances: BTreeSet::new(),
        }
    }

    /// Sealed identity of this authority source.
    #[must_use]
    pub fn identity(&self) -> &AuthoritySourceIdentity {
        &self.identity
    }

    /// Current monotonic source revision (0 before the first publish).
    #[must_use]
    pub const fn current_revision(&self) -> AuthoritySourceRevision {
        AuthoritySourceRevision(self.current_revision)
    }

    /// Number of published snapshots.
    #[must_use]
    pub fn published_count(&self) -> usize {
        self.snapshots.len()
    }

    /// Binds a store instance identity to this authority source. A handle
    /// used together with that store must carry the same binding (AS-11).
    pub fn bind_store_instance(&mut self, instance_identity_hex: &str) {
        self.bound_store_instances
            .insert(instance_identity_hex.to_string());
    }

    /// Publishes a snapshot as the new current revision. The registry takes
    /// ownership; the caller retains no privileged path to the published
    /// copy. Every outstanding handle becomes stale.
    pub fn publish(&mut self, snapshot: AuthoritySnapshot) -> AuthoritySourceRevision {
        self.current_revision += 1;
        self.snapshots.insert(self.current_revision, snapshot);
        AuthoritySourceRevision(self.current_revision)
    }

    /// Mints a sealed handle for the current revision, optionally binding it
    /// to one store instance.
    ///
    /// # Errors
    /// TBV-003 when no snapshot has been published yet; TBV-010 when the
    /// requested store binding is unknown to this source.
    pub fn issue_handle(
        &self,
        bound_store_instance: Option<&str>,
    ) -> Result<VerifiedAuthoritySnapshotHandle, TrustedBoundaryError> {
        if self.current_revision == 0 {
            return Err(TrustedBoundaryError::SnapshotNotRegistered {
                detail: "authority source has no published snapshot (TBV-003)".to_string(),
            });
        }
        if let Some(instance) = bound_store_instance
            && !self.bound_store_instances.contains(instance)
        {
            return Err(TrustedBoundaryError::StoreSourceBindingMismatch {
                detail: format!(
                    "store instance {instance} is not bound to authority source {}",
                    self.identity.as_str()
                ),
            });
        }
        Ok(VerifiedAuthoritySnapshotHandle {
            source_identity: self.identity.clone(),
            revision: AuthoritySourceRevision(self.current_revision),
            bound_store_instance: bound_store_instance.map(str::to_string),
            provenance: TEST_ONLY_AUTHORITY_SOURCE,
        })
    }

    /// Resolves a handle to the trusted snapshot, but only when the handle
    /// originates from this registry and still names the current revision.
    /// This is the single authority read used by protected commit paths.
    ///
    /// # Errors
    /// TBV-006 foreign source, TBV-005 stale revision, TBV-003 missing copy.
    pub fn resolve_current<'a>(
        &'a self,
        handle: &VerifiedAuthoritySnapshotHandle,
    ) -> Result<&'a AuthoritySnapshot, TrustedBoundaryError> {
        if handle.source_identity != self.identity {
            return Err(TrustedBoundaryError::ForeignAuthoritySource {
                detail: format!(
                    "handle source {} does not match registry {}",
                    handle.source_identity.as_str(),
                    self.identity.as_str()
                ),
            });
        }
        if handle.provenance != TEST_ONLY_AUTHORITY_SOURCE {
            return Err(TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
                detail: "handle lacks the TEST_ONLY authority source marker (TBV-001)".to_string(),
            });
        }
        if handle.revision.raw() != self.current_revision {
            return Err(TrustedBoundaryError::StaleSnapshotHandle {
                detail: format!(
                    "handle revision {} superseded by current {} (TBV-005)",
                    handle.revision.raw(),
                    self.current_revision
                ),
            });
        }
        self.snapshots.get(&self.current_revision).ok_or_else(|| {
            TrustedBoundaryError::SnapshotNotRegistered {
                detail: "current revision has no published snapshot (TBV-003)".to_string(),
            }
        })
    }

    /// P30: resolves `handle` against the live registry and mints a sealed
    /// current-revision verdict. The re-resolution happens at the commit
    /// point, so a registry advance, a foreign source or a revoked snapshot
    /// fails closed here rather than being asserted by the caller
    /// (INV-P30-03). The returned value is the only accepted input to the
    /// protected commit's freshness check; a bare `u64` is no longer
    /// sufficient.
    ///
    /// # Errors
    /// TBV-006 foreign source, TBV-005 stale revision, TBV-001 missing
    /// marker, TBV-003 missing snapshot.
    pub fn resolve_current_revision(
        &self,
        handle: &VerifiedAuthoritySnapshotHandle,
    ) -> Result<CurrentAuthorityRevision, TrustedBoundaryError> {
        // The live resolution is the authority read; its borrow is released
        // before constructing the owned verdict.
        self.resolve_current(handle)?;
        Ok(CurrentAuthorityRevision {
            source_identity: self.identity.clone(),
            revision: self.current_revision,
            marker: TEST_ONLY_AUTHORITY_SOURCE,
        })
    }

    /// Verifies that a handle's store binding matches the store used by the
    /// protected commit (AS-11).
    ///
    /// # Errors
    /// TBV-010 on any mismatch.
    pub fn verify_store_binding(
        &self,
        handle: &VerifiedAuthoritySnapshotHandle,
        instance_identity_hex: &str,
    ) -> Result<(), TrustedBoundaryError> {
        match handle.bound_store_instance() {
            Some(bound) if bound == instance_identity_hex => Ok(()),
            Some(bound) => Err(TrustedBoundaryError::StoreSourceBindingMismatch {
                detail: format!(
                    "handle bound to store {bound}, commit uses {instance_identity_hex} (TBV-010)"
                ),
            }),
            None => Err(TrustedBoundaryError::StoreSourceBindingMismatch {
                detail: "handle has no store binding for a store-scoped commit (TBV-010)"
                    .to_string(),
            }),
        }
    }

    /// Classifies a bare caller-supplied snapshot. Without registry
    /// resolution it can never exceed the self-consistent level.
    #[must_use]
    pub fn classify_caller_snapshot(snapshot: &AuthoritySnapshot) -> AuthorityProvenanceLevel {
        if snapshot.object_count() > 0 {
            AuthorityProvenanceLevel::SnapshotSelfConsistent
        } else {
            AuthorityProvenanceLevel::CallerSuppliedSnapshot
        }
    }
}
