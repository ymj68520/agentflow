//! Exact EffectIntent (v6 §22.10/§24.13; SPEC P8 §4): one concrete resource
//! operation with complete exact binding. The intent carries everything the
//! eight-facet grant gate evaluates; a grant binds the intent's complete
//! digest, which closes the parameter TOCTOU gap (§24.13 L4535).
//!
//! The frozen `EffectIntentDigest` byte layout does not exist
//! (`EffectIntentDigest` audit status = MISSING), so the digest here is an
//! internal restricted derivation (plain SHA-256 via the P5 helper, no
//! digest domain, no wire ABI) and equality is additionally checked over the
//! typed fields.

use crate::identity::EffectIntentId;
use af_durability::journal::internal_sha2;
use af_durability::{ExecutionEpoch, RunIdentity};
use af_effect::{EffectIdempotencyQualifier, EffectOperationRef};
use af_flow::{ConfidentialityLabelRef, TaintRef};
use af_semantic::PrimitiveConstant;
use af_worker_protocol::{AttemptId, InvocationId};
use std::collections::BTreeMap;

/// Why the effect is executed (v6 §22.10): forward work, controlled
/// reconciliation, or compensation. Reconciliation and compensation are
/// themselves effects needing their own grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    Forward,
    Reconciliation,
    Compensation,
}

/// One exact named argument bound into the intent (not a mechanism
/// capability; arguments participate in the digest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactArgument {
    pub name: String,
    pub value: PrimitiveConstant,
}

/// Recovery class of the target effect (mirrors the frozen safety classes
/// the reducer/recovery semantics already distinguish).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryContract {
    Pure,
    Idempotent,
    KeyedIdempotent,
    Reconcilable,
    Compensatable,
    Unsafe,
}

/// The security subject (acting identity) — distinct from the agent
/// definition and from any LLM (v6 §8.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    pub principal_id: String,
    pub actor: String,
    /// Root delegation grant this subject acts under (its ceiling is
    /// evaluated by the authority facet).
    pub delegation_root: String,
}

/// Logical resource identity the selector resolved to at request time
/// (deployment/run binding; not a physical handle).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LogicalResourceIdentity {
    /// IR requirement port the resource was bound to.
    pub requirement_port_no: u32,
    /// Exact scope bindings of the resolved resource.
    pub scope: BTreeMap<String, String>,
    /// Nominal resource type (`spec/type` key).
    pub resource_type_key: String,
}

/// The exact, fully-bound effect intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactEffectIntent {
    pub id: EffectIntentId,
    pub run: RunIdentity,
    pub scope_key: String,
    pub invocation: InvocationId,
    pub attempt: AttemptId,
    pub attempt_generation: u64,
    pub operation: EffectOperationRef,
    pub resource: LogicalResourceIdentity,
    pub arguments: Vec<ExactArgument>,
    pub subject: Subject,
    pub purpose: Purpose,
    pub provenance: Vec<String>,
    pub labels: Vec<ConfidentialityLabelRef>,
    pub taints: Vec<TaintRef>,
    pub idempotency: EffectIdempotencyQualifier,
    /// Stable provider idempotency key (only meaningful for keyed/natural
    /// idempotency); duplicate dispatches reuse it.
    pub idempotency_key: String,
    pub recovery_contract: RecoveryContract,
}

impl ExactEffectIntent {
    /// Internal exact-intent digest over every authorization-relevant
    /// field (internal SHA-256; NOT a frozen EffectIntentDigest ABI).
    #[must_use]
    pub fn digest_hex(&self) -> String {
        use std::fmt::Write as _;
        let mut m = String::new();
        let _ = writeln!(
            m,
            "intent/{}/{}/{}/{}/{}",
            self.run.run_id, self.run.epoch.0, self.scope_key, self.invocation, self.attempt
        );
        let _ = writeln!(m, "gen={}", self.attempt_generation);
        let _ = writeln!(m, "op={}/{}", self.operation.catalog, self.operation.name);
        let _ = writeln!(
            m,
            "resource={}/port{}/{:?}",
            self.resource.resource_type_key, self.resource.requirement_port_no, self.resource.scope
        );
        for argument in &self.arguments {
            let _ = writeln!(m, "arg/{}={:?}", argument.name, argument.value);
        }
        let _ = writeln!(
            m,
            "subject={}/{}/{}",
            self.subject.principal_id, self.subject.actor, self.subject.delegation_root
        );
        let _ = writeln!(m, "purpose={:?}", self.purpose);
        for node in &self.provenance {
            let _ = writeln!(m, "prov/{node}");
        }
        for label in &self.labels {
            let _ = writeln!(m, "label/{}/{}", label.catalog, label.name);
        }
        for taint in &self.taints {
            let _ = writeln!(m, "taint/{}/{}", taint.catalog, taint.name);
        }
        let _ = writeln!(
            m,
            "idem={:?}/key/{}",
            self.idempotency, self.idempotency_key
        );
        let _ = write!(m, "recovery={:?}", self.recovery_contract);
        hex::encode(internal_sha2(m.as_bytes()))
    }

    /// The declared atom selector this intent claims (port + exact scopes).
    #[must_use]
    pub fn scope_bindings(&self) -> Vec<af_effect::ScopeBinding> {
        self.resource
            .scope
            .iter()
            .map(|(key, value)| af_effect::ScopeBinding {
                key: key.clone(),
                value: value.clone(),
            })
            .collect()
    }

    /// Whether a grant bound to `bound_digest` still covers this intent
    /// under the current generation (TOCTOU: parameter change, resource
    /// rebind or generation change invalidates the grant).
    #[must_use]
    pub fn grant_still_covers(&self, bound_digest: &str, current_generation: u64) -> bool {
        self.digest_hex() == bound_digest && self.attempt_generation == current_generation
    }

    /// The run/epoch this intent belongs to (convenience for gates).
    #[must_use]
    pub fn run_identity(&self) -> RunIdentity {
        self.run.clone()
    }

    /// The epoch value as u64.
    #[must_use]
    pub fn epoch(&self) -> ExecutionEpoch {
        self.run.epoch
    }

    /// The adapter contract this intent targets.
    #[must_use]
    pub fn adapter_contract(&self) -> String {
        format!("adapter/{}", self.resource.resource_type_key)
    }
}
