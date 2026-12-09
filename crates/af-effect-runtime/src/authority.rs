//! Identity, Delegation and Authority (v6 §8, §22.14, §24.16; SPEC P8 §6).
//!
//! Identity ≠ Authority ≠ Credential: principals, grants and credentials are
//! different objects in different crates. Authority only attenuates:
//! `A_task ⊑ A_agent/scope ⊑ A_run ⊑ A_delegator`. Delegation defaults to
//! no-redelegation; cycles, depth overflow, ceiling amplification, expired
//! and revoked grants all fail closed. Live safety may narrow old runs but
//! never widen them (v6 §7.3 L1011).

use crate::intent::ExactEffectIntent;
use crate::time::LogicalInstant;
use af_effect::EffectOperationRef;
use std::collections::BTreeSet;

/// Frozen principal kinds (v6 §24.16). Agent definitions and LLMs are
/// deliberately absent: neither is a security principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrincipalKind {
    Human,
    Service,
    Workload,
    ExternalSystem,
    PlatformService,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Principal {
    pub id: String,
    pub kind: PrincipalKind,
}

impl Principal {
    #[must_use]
    pub fn new(id: impl Into<String>, kind: PrincipalKind) -> Self {
        Self {
            id: id.into(),
            kind,
        }
    }
}

/// The authority ceiling of one grant: a closed set of operations and a
/// closed set of `(resource_type, scope_key=value)` entries it may touch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuthorityCeiling {
    pub operations: BTreeSet<String>,
    pub resources: BTreeSet<(String, String, String)>,
}

fn op_key(op: &EffectOperationRef) -> String {
    format!("{}/{}", op.catalog, op.name)
}

impl AuthorityCeiling {
    pub fn allow_operation(&mut self, op: &EffectOperationRef) {
        self.operations.insert(op_key(op));
    }

    pub fn allow_resource(&mut self, resource_type: &str, key: &str, value: &str) {
        self.resources
            .insert((resource_type.to_owned(), key.to_owned(), value.to_owned()));
    }

    /// `self ⊑ other`: no operation/resource outside the other's ceiling.
    #[must_use]
    pub fn subset_of(&self, other: &AuthorityCeiling) -> bool {
        self.operations.is_subset(&other.operations) && self.resources.is_subset(&other.resources)
    }

    #[must_use]
    pub fn covers(&self, intent: &ExactEffectIntent) -> bool {
        if !self.operations.contains(&op_key(&intent.operation)) {
            return false;
        }
        intent.resource.scope.iter().all(|(key, value)| {
            self.resources.contains(&(
                intent.resource.resource_type_key.clone(),
                key.clone(),
                value.clone(),
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantState {
    Active,
    Revoked,
}

/// One delegation grant (v6 §8.4 field list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationGrant {
    pub id: String,
    pub issuer: Principal,
    pub grantee: String,
    pub ceiling: AuthorityCeiling,
    pub purpose: String,
    /// Run this grant is bound to (`None` only for the root delegator).
    pub run_binding: Option<String>,
    pub scope_binding: Option<String>,
    pub expiry: Option<LogicalInstant>,
    pub can_redelegate: bool,
    pub max_delegation_depth: u8,
    pub parent_grant: Option<String>,
    pub state: GrantState,
}

/// Why an authority chain fails (fail-closed vocabulary).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityDenial {
    UnknownGrant {
        id: String,
    },
    WrongGrantee {
        grant: String,
        expected: String,
        actual: String,
    },
    RunMismatch {
        grant: String,
        run: String,
    },
    ScopeMismatch {
        grant: String,
        scope: String,
    },
    CeilingAmplification {
        grant: String,
    },
    RedelegationNotPermitted {
        parent: String,
    },
    DelegationCycle {
        grant: String,
    },
    DepthExceeded {
        grant: String,
        max: u8,
    },
    Expired {
        grant: String,
    },
    Revoked {
        grant: String,
    },
    OutsideRunEnvelope,
    LiveSafetyRevoked {
        operation: String,
    },
}

/// The store of delegation grants (Security Authority plane evidence).
#[derive(Debug, Clone, Default)]
pub struct DelegationChain {
    grants: std::collections::BTreeMap<String, DelegationGrant>,
}

impl DelegationChain {
    pub fn register(&mut self, grant: DelegationGrant) -> Result<(), AuthorityDenial> {
        // Structural validation of one link against its already-registered
        // parent.
        if let Some(parent_id) = &grant.parent_grant {
            let parent = self
                .grants
                .get(parent_id)
                .ok_or_else(|| AuthorityDenial::UnknownGrant {
                    id: parent_id.clone(),
                })?
                .clone();
            if !parent.can_redelegate {
                return Err(AuthorityDenial::RedelegationNotPermitted {
                    parent: parent_id.clone(),
                });
            }
            if !grant.ceiling.subset_of(&parent.ceiling) {
                return Err(AuthorityDenial::CeilingAmplification {
                    grant: grant.id.clone(),
                });
            }
            if grant.max_delegation_depth > parent.max_delegation_depth {
                return Err(AuthorityDenial::DepthExceeded {
                    grant: grant.id.clone(),
                    max: parent.max_delegation_depth,
                });
            }
        }
        self.grants.insert(grant.id.clone(), grant);
        Ok(())
    }

    /// Walks the chain from the acting grant up to the root, validating
    /// state, expiry, binding, depth, cycles and monotonic attenuation.
    /// Returns the effective ceiling (intersection along the chain).
    pub fn effective_ceiling(
        &self,
        acting_grant: &str,
        grantee: &str,
        run_id: &str,
        scope_key: &str,
        now: LogicalInstant,
    ) -> Result<AuthorityCeiling, AuthorityDenial> {
        let mut current_id = acting_grant.to_owned();
        let mut depth: u8 = 0;
        let mut seen = BTreeSet::new();
        let mut ceiling: Option<AuthorityCeiling> = None;
        loop {
            if !seen.insert(current_id.clone()) {
                return Err(AuthorityDenial::DelegationCycle { grant: current_id });
            }
            let grant = self
                .grants
                .get(&current_id)
                .ok_or_else(|| AuthorityDenial::UnknownGrant {
                    id: current_id.clone(),
                })?
                .clone();
            if grant.state == GrantState::Revoked {
                return Err(AuthorityDenial::Revoked {
                    grant: grant.id.clone(),
                });
            }
            if now.is_expired(grant.expiry) {
                return Err(AuthorityDenial::Expired {
                    grant: grant.id.clone(),
                });
            }
            if depth > grant.max_delegation_depth {
                return Err(AuthorityDenial::DepthExceeded {
                    grant: grant.id.clone(),
                    max: grant.max_delegation_depth,
                });
            }
            if grant.grantee != grantee {
                return Err(AuthorityDenial::WrongGrantee {
                    grant: grant.id.clone(),
                    expected: grant.grantee.clone(),
                    actual: grantee.to_owned(),
                });
            }
            if let Some(bound_run) = &grant.run_binding {
                if bound_run != run_id {
                    return Err(AuthorityDenial::RunMismatch {
                        grant: grant.id.clone(),
                        run: run_id.to_owned(),
                    });
                }
            }
            if let Some(bound_scope) = &grant.scope_binding {
                if bound_scope != scope_key {
                    return Err(AuthorityDenial::ScopeMismatch {
                        grant: grant.id.clone(),
                        scope: scope_key.to_owned(),
                    });
                }
            }
            ceiling = Some(match ceiling {
                None => grant.ceiling.clone(),
                Some(prior) => intersect(&prior, &grant.ceiling),
            });
            match grant.parent_grant {
                None => return Ok(ceiling.expect("chain has at least one grant")),
                Some(parent) => {
                    depth += 1;
                    current_id = parent;
                }
            }
        }
    }

    pub fn revoke(&mut self, grant_id: &str) -> Result<(), AuthorityDenial> {
        let grant = self
            .grants
            .get_mut(grant_id)
            .ok_or_else(|| AuthorityDenial::UnknownGrant {
                id: grant_id.to_owned(),
            })?;
        grant.state = GrantState::Revoked;
        Ok(())
    }
}

fn intersect(a: &AuthorityCeiling, b: &AuthorityCeiling) -> AuthorityCeiling {
    intersect_ceilings(a, b)
}

/// Public intersection used by the grant gate (chain ceiling ∩ scope).
#[must_use]
pub fn intersect_ceilings(a: &AuthorityCeiling, b: &AuthorityCeiling) -> AuthorityCeiling {
    AuthorityCeiling {
        operations: a.operations.intersection(&b.operations).cloned().collect(),
        resources: a.resources.intersection(&b.resources).cloned().collect(),
    }
}

/// The run authority envelope admitted at run start (v6 §24.16): principal
/// plus the root effect ceiling. Scopes/children may only attenuate.
#[derive(Debug, Clone)]
pub struct RunAuthorityEnvelope {
    pub run_id: String,
    pub principal: Principal,
    pub acting_grant: String,
    pub ceiling: AuthorityCeiling,
}

/// Live safety overlay (v6 §7.3/§22.14): revisioned narrowing. The store
/// refuses any overlay that would widen the previous effective ceiling.
#[derive(Debug, Clone, Default)]
pub struct LiveSafetyOverlay {
    pub revision: u64,
    revoked_operations: BTreeSet<String>,
    ceiling: AuthorityCeiling,
    initialized: bool,
}

impl LiveSafetyOverlay {
    /// Applies a revision. `narrowed` must not contain anything outside the
    /// admitted envelope (widening is refused); explicit op revocations are
    /// intersected in.
    pub fn apply_narrowing(
        &mut self,
        revision: u64,
        admitted: &AuthorityCeiling,
        narrowed: &AuthorityCeiling,
        revoke_operations: &[EffectOperationRef],
    ) -> Result<(), AuthorityDenial> {
        if revision <= self.revision && self.initialized {
            // Old revisions cannot be re-applied over newer ones.
            return Err(AuthorityDenial::LiveSafetyRevoked {
                operation: format!("stale revision {revision}"),
            });
        }
        if !narrowed.subset_of(admitted) {
            return Err(AuthorityDenial::CeilingAmplification {
                grant: format!("live-safety revision {revision}"),
            });
        }
        // A new revision must not widen the PREVIOUS effective ceiling
        // (revocations are sticky). First revision compares to admitted.
        if self.initialized {
            let mut prev = intersect_ceilings(&self.ceiling, admitted);
            for revoked in &self.revoked_operations {
                prev.operations.remove(revoked);
            }
            if !narrowed.subset_of(&prev) {
                return Err(AuthorityDenial::CeilingAmplification {
                    grant: format!("live-safety revision {revision} widened a prior narrowing"),
                });
            }
        }
        self.revision = revision;
        self.ceiling = narrowed.clone();
        self.revoked_operations
            .extend(revoke_operations.iter().map(op_key));
        self.initialized = true;
        Ok(())
    }

    /// The authority facet check for one intent.
    pub fn check(
        &self,
        intent: &ExactEffectIntent,
        chain_ceiling: &AuthorityCeiling,
        run_envelope: &RunAuthorityEnvelope,
    ) -> Result<(), AuthorityDenial> {
        if intent.subject.principal_id != run_envelope.principal.id {
            return Err(AuthorityDenial::OutsideRunEnvelope);
        }
        let operation = op_key(&intent.operation);
        if self.revoked_operations.contains(&operation) {
            return Err(AuthorityDenial::LiveSafetyRevoked { operation });
        }
        let effective = if self.initialized {
            intersect(chain_ceiling, &self.ceiling)
        } else {
            chain_ceiling.clone()
        };
        if !effective.covers(intent) || !run_envelope.ceiling.covers(intent) {
            return Err(AuthorityDenial::OutsideRunEnvelope);
        }
        Ok(())
    }
}
