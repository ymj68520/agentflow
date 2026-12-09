//! FakeProvider: the only simulated external system behind the adapter
//! gate (v6 §24.13; SPEC P8 §10.3). No I/O, no real LLM/HTTP/DB. It counts
//! calls per stable idempotency key, injects outcomes/lost responses, and
//! refuses stale generations. Duplicate dispatch under one key executes at
//! most once.

use crate::receipt::ObservedReality;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderErrorKind {
    /// Call reached the provider but the response was lost (the effect may
    /// have happened: UNKNOWN gap, never NOT_APPLIED).
    ResponseLost,
    /// The provider rejected a stale execution generation.
    StaleGeneration,
    /// Unknown idempotency key with no configured result.
    Unconfigured,
}

#[derive(Debug, Clone)]
pub struct ProviderCallResult {
    pub reality: ObservedReality,
    pub observed_state: String,
}

#[derive(Default)]
pub struct FakeProvider {
    /// Execution count per idempotency key (duplicate dispatch stays 1).
    calls: BTreeMap<String, u64>,
    /// Injected reality per key (default APPLIED).
    injected: BTreeMap<String, ObservedReality>,
    /// Keys whose response is lost after execution.
    lose_response: BTreeSet<String>,
    /// Keys that always reject stale generations.
    reject_stale: BTreeSet<String>,
}

impl FakeProvider {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inject_reality(&mut self, idempotency_key: &str, reality: ObservedReality) {
        self.injected.insert(idempotency_key.to_owned(), reality);
    }

    pub fn lose_response(&mut self, idempotency_key: &str) {
        self.lose_response.insert(idempotency_key.to_owned());
    }

    pub fn reject_stale_generation(&mut self, idempotency_key: &str) {
        self.reject_stale.insert(idempotency_key.to_owned());
    }

    /// Call count for one key (the central enforcement evidence: denied
    /// paths keep this at zero).
    #[must_use]
    pub fn call_count(&self, idempotency_key: &str) -> u64 {
        self.calls.get(idempotency_key).copied().unwrap_or(0)
    }

    /// Total provider executions (all keys).
    #[must_use]
    pub fn total_calls(&self) -> u64 {
        self.calls.values().sum()
    }

    /// Simulated provider invocation with a stable idempotency key.
    /// Returns `Err(ResponseLost)` after execution (retry must reconcile),
    /// never treating the effect as NOT_APPLIED.
    pub fn call(
        &mut self,
        idempotency_key: &str,
        presented_generation: u64,
        current_generation: u64,
    ) -> Result<ProviderCallResult, ProviderError> {
        if self.reject_stale.contains(idempotency_key) && presented_generation != current_generation
        {
            return Err(ProviderError {
                kind: ProviderErrorKind::StaleGeneration,
            });
        }
        // Idempotency: same key already executed returns the prior reality
        // without a second execution.
        if self.calls.contains_key(idempotency_key) {
            let reality = self
                .injected
                .get(idempotency_key)
                .copied()
                .unwrap_or(ObservedReality::Applied);
            return Ok(ProviderCallResult {
                reality,
                observed_state: "idempotent-redelivery".to_owned(),
            });
        }
        *self.calls.entry(idempotency_key.to_owned()).or_insert(0) += 1;
        if self.lose_response.contains(idempotency_key) {
            return Err(ProviderError {
                kind: ProviderErrorKind::ResponseLost,
            });
        }
        let reality = self
            .injected
            .get(idempotency_key)
            .copied()
            .unwrap_or(ObservedReality::Applied);
        Ok(ProviderCallResult {
            reality,
            observed_state: format!("{reality:?}").to_lowercase(),
        })
    }
}
