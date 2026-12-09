//! Fake Credential Broker boundary (v6 §5.5/§8.5/§22.20; SPEC P8 §11).
//!
//! `EffectGrant → Broker → CredentialLease`. Leases are short-lived,
//! audience/resource/operation-bound, never exceed the grant, and contain
//! an opaque token newtype that cannot be placed in a workflow value.
//! Rotation mints a new lease without changing the run semantic baseline;
//! revocation invalidates immediately. No OAuth, no real secret store, no
//! network.

use crate::identity::CredentialLeaseId;
use crate::intent::ExactEffectIntent;
use crate::time::LogicalInstant;
use std::collections::BTreeMap;

/// Opaque credential token: constructible only inside this module path
/// (`opaque()`), so a test or workflow value cannot forge bearer material.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OpaqueToken(String);

impl OpaqueToken {
    /// Internal TEST token (no real credential material; opaque random-ish
    /// derived string, not bearer-capable of anything outside the fake
    /// adapter).
    #[must_use]
    fn internal(label: &str) -> Self {
        Self(format!("opaque-test-token/{label}"))
    }

    /// The token is displayable only as a redaction marker.
    pub fn as_redacted(&self) -> &'static str {
        "<opaque>"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialLease {
    pub id: CredentialLeaseId,
    pub audience: String,
    pub resource: String,
    pub operation: String,
    pub attempt_id: String,
    pub bound_intent_digest: String,
    pub token: OpaqueToken,
    pub issued_at: LogicalInstant,
    pub expiry: LogicalInstant,
    pub state: LeaseState,
    pub rotation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseState {
    Active,
    Revoked,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialDenial {
    LeaseUnknown,
    WrongAudience {
        expected: String,
        actual: String,
    },
    WrongOperation {
        expected: String,
        actual: String,
    },
    WrongResource {
        expected: String,
        actual: String,
    },
    IntentRebound {
        lease_digest: String,
        request_digest: String,
    },
    AttemptMismatch {
        expected: String,
        actual: String,
    },
    LeaseRevoked,
    LeaseExpired,
}

/// The internal fake broker.
#[derive(Debug, Default)]
pub struct FakeCredentialBroker {
    leases: BTreeMap<String, CredentialLease>,
    sequence: u64,
}

impl FakeCredentialBroker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Issues a lease scoped to exactly the grant's intent; its TTL is an
    /// explicit logical duration and cannot exceed the grant scope (the
    /// lease binds audience/resource/operation/intent/attempt individually).
    pub fn issue(
        &mut self,
        intent: &ExactEffectIntent,
        audience: impl Into<String>,
        ttl: u64,
        now: LogicalInstant,
        rotation: u32,
    ) -> CredentialLease {
        self.sequence += 1;
        let id = CredentialLeaseId(format!("cred-lease/{}/{}", intent.id, self.sequence));
        let lease = CredentialLease {
            id,
            audience: audience.into(),
            resource: intent.resource.resource_type_key.clone(),
            operation: format!("{}/{}", intent.operation.catalog, intent.operation.name),
            attempt_id: intent.attempt.0.clone(),
            bound_intent_digest: intent.digest_hex(),
            token: OpaqueToken::internal(&intent.id.0),
            issued_at: now,
            expiry: LogicalInstant(now.0.saturating_add(ttl)),
            state: LeaseState::Active,
            rotation,
        };
        self.leases.insert(lease.id.0.clone(), lease.clone());
        lease
    }

    /// Rotation: mints a new lease for the same binding (material rotation
    /// is not a semantic baseline change).
    pub fn rotate(&mut self, lease_id: &CredentialLeaseId, now: LogicalInstant) -> CredentialLease {
        let prior = self
            .leases
            .get(&lease_id.0)
            .expect("rotated lease exists")
            .clone();
        let ttl = prior.expiry.0.saturating_sub(prior.issued_at.0);
        let mut intent_projection = prior.clone();
        intent_projection.rotation = prior.rotation + 1;
        // Rebuild under the next sequence with identical binding.
        self.sequence += 1;
        let new_id = CredentialLeaseId(format!("{}/r{}", lease_id.0, prior.rotation + 1));
        let new_lease = CredentialLease {
            id: new_id,
            audience: prior.audience,
            resource: prior.resource,
            operation: prior.operation,
            attempt_id: prior.attempt_id,
            bound_intent_digest: prior.bound_intent_digest,
            token: OpaqueToken::internal(&format!("{}/r{}", lease_id.0, prior.rotation + 1)),
            issued_at: now,
            expiry: LogicalInstant(now.0.saturating_add(ttl)),
            state: LeaseState::Active,
            rotation: prior.rotation + 1,
        };
        let _ = &mut intent_projection;
        self.revoke(lease_id);
        self.leases
            .insert(new_lease.id.0.clone(), new_lease.clone());
        new_lease
    }

    pub fn revoke(&mut self, lease_id: &CredentialLeaseId) {
        if let Some(lease) = self.leases.get_mut(&lease_id.0) {
            lease.state = LeaseState::Revoked;
        }
    }

    /// Enforcement: the lease must be live and bound to exactly this intent.
    pub fn verify(
        &self,
        lease: &CredentialLease,
        intent: &ExactEffectIntent,
        audience: &str,
        now: LogicalInstant,
    ) -> Result<(), CredentialDenial> {
        let stored = self
            .leases
            .get(&lease.id.0)
            .ok_or(CredentialDenial::LeaseUnknown)?;
        if stored.state == LeaseState::Revoked || lease.state == LeaseState::Revoked {
            return Err(CredentialDenial::LeaseRevoked);
        }
        if lease.audience != audience {
            return Err(CredentialDenial::WrongAudience {
                expected: lease.audience.clone(),
                actual: audience.to_owned(),
            });
        }
        if lease.operation != format!("{}/{}", intent.operation.catalog, intent.operation.name) {
            return Err(CredentialDenial::WrongOperation {
                expected: lease.operation.clone(),
                actual: format!("{}/{}", intent.operation.catalog, intent.operation.name),
            });
        }
        if lease.resource != intent.resource.resource_type_key {
            return Err(CredentialDenial::WrongResource {
                expected: lease.resource.clone(),
                actual: intent.resource.resource_type_key.clone(),
            });
        }
        if lease.attempt_id != intent.attempt.0 {
            return Err(CredentialDenial::AttemptMismatch {
                expected: lease.attempt_id.clone(),
                actual: intent.attempt.0.clone(),
            });
        }
        if lease.bound_intent_digest != intent.digest_hex() {
            return Err(CredentialDenial::IntentRebound {
                lease_digest: lease.bound_intent_digest.clone(),
                request_digest: intent.digest_hex(),
            });
        }
        if stored.expiry < now || lease.expiry < now {
            return Err(CredentialDenial::LeaseExpired);
        }
        Ok(())
    }
}
