//! Platform governance: tenant eligibility and cross-run Quota
//! (v6 §10/§22.16/§24.17). Quota ≠ Semantic Budget ≠ Usage Evidence:
//! quota is live cross-run platform governance with an independent
//! ledger, and governance unavailability or an unknown quota fails
//! closed rather than defaulting to allowed.

use crate::identity::TenantId;
use std::collections::BTreeMap;

/// Controlled priority enumeration (v6 L1527: no arbitrary max-int
/// priority; priority can never bypass quota/trust/residency).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    Bulk = 0,
    #[default]
    Normal = 1,
    High = 2,
    Critical = 3,
}

/// One platform quota dimension (admission concurrency per tenant).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaLimit {
    pub max_concurrent_runs: u32,
    pub max_pending: u32,
}

impl Default for QuotaLimit {
    fn default() -> Self {
        Self {
            max_concurrent_runs: 10,
            max_pending: 100,
        }
    }
}

/// Why governance refuses admission (operational, never a workflow
/// failure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernanceDenial {
    UnknownTenant,
    TenantIneligible,
    QuotaExceeded { limit: u32, used: u32 },
    PendingQuotaExceeded { limit: u32, used: u32 },
    GovernanceUnavailable,
}

/// Eligibility policy (trust/safety gates beyond quota).
#[derive(Debug, Clone, Default)]
pub struct EligibilityPolicy {
    eligible_tenants: BTreeMap<String, bool>,
    /// Safety restrictions that must be satisfied by the work's
    /// requirement tags (simple exact-match internal model).
    required_safety_tags: Vec<String>,
    available: bool,
}

impl EligibilityPolicy {
    /// An available policy; [`Default`] intentionally fails closed
    /// (`available = false`) so an unconfigured governance service
    /// never admits work.
    #[must_use]
    pub fn new() -> Self {
        Self {
            available: true,
            ..Default::default()
        }
    }

    pub fn allow_tenant(&mut self, tenant: impl Into<String>) {
        self.eligible_tenants.insert(tenant.into(), true);
    }

    pub fn require_safety_tag(&mut self, tag: impl Into<String>) {
        self.required_safety_tags.push(tag.into());
    }

    /// Simulates policy-service outage: while unavailable every check
    /// fails closed (distinct from an explicit denial).
    pub fn set_available(&mut self, available: bool) {
        self.available = available;
    }

    pub fn check(&self, tenant: &TenantId, safety_tags: &[String]) -> Result<(), GovernanceDenial> {
        if !self.available {
            return Err(GovernanceDenial::GovernanceUnavailable);
        }
        match self.eligible_tenants.get(&tenant.0) {
            Some(true) => {}
            _ => return Err(GovernanceDenial::UnknownTenant),
        }
        for required in &self.required_safety_tags {
            if !safety_tags.contains(required) {
                return Err(GovernanceDenial::TenantIneligible);
            }
        }
        Ok(())
    }
}

/// Cross-run quota ledger per tenant. Counters are admission side state,
/// not workflow semantics.
#[derive(Debug, Clone, Default)]
pub struct QuotaLedger {
    limits: BTreeMap<String, QuotaLimit>,
    concurrent: BTreeMap<String, u32>,
    pending: BTreeMap<String, u32>,
}

impl QuotaLedger {
    pub fn set_limit(&mut self, tenant: impl Into<String>, limit: QuotaLimit) {
        self.limits.insert(tenant.into(), limit);
    }

    /// Admission check + reservation in one step (the quota analogue of
    /// atomic admission reservation). Unknown quota ⇒ fail closed.
    pub fn admit_pending(&mut self, tenant: &TenantId) -> Result<(), GovernanceDenial> {
        let Some(limit) = self.limits.get(&tenant.0) else {
            return Err(GovernanceDenial::UnknownTenant);
        };
        let used = self.pending.get(&tenant.0).copied().unwrap_or(0);
        if used >= limit.max_pending {
            return Err(GovernanceDenial::PendingQuotaExceeded {
                limit: limit.max_pending,
                used,
            });
        }
        *self.pending.entry(tenant.0.clone()).or_insert(0) += 1;
        Ok(())
    }

    /// Promotes pending work to a concurrent run (governed concurrency).
    pub fn promote(&mut self, tenant: &TenantId) -> Result<(), GovernanceDenial> {
        let Some(limit) = self.limits.get(&tenant.0).cloned() else {
            return Err(GovernanceDenial::UnknownTenant);
        };
        let used = self.concurrent.get(&tenant.0).copied().unwrap_or(0);
        if used >= limit.max_concurrent_runs {
            return Err(GovernanceDenial::QuotaExceeded {
                limit: limit.max_concurrent_runs,
                used,
            });
        }
        // One pending item is consumed per promotion.
        let pending = self.pending.entry(tenant.0.clone()).or_insert(0);
        *pending = pending.saturating_sub(1);
        *self.concurrent.entry(tenant.0.clone()).or_insert(0) += 1;
        Ok(())
    }

    pub fn complete_run(&mut self, tenant: &TenantId) {
        let current = self.concurrent.entry(tenant.0.clone()).or_insert(0);
        *current = current.saturating_sub(1);
    }

    pub fn release_pending(&mut self, tenant: &TenantId) {
        let current = self.pending.entry(tenant.0.clone()).or_insert(0);
        *current = current.saturating_sub(1);
    }

    #[must_use]
    pub fn concurrent(&self, tenant: &TenantId) -> u32 {
        self.concurrent.get(&tenant.0).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn pending(&self, tenant: &TenantId) -> u32 {
        self.pending.get(&tenant.0).copied().unwrap_or(0)
    }
}
