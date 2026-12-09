//! Runtime resource model (v6 §5.2, §22.13, §24.13; SPEC P8 §5):
//! the upper half of the frozen chain
//! `ResourceType → ResourceSlot → ResourceBinding → LogicalResourceIdentity
//! → ResourceHandle → ResourceAdapter → PhysicalResource`.
//!
//! Only the first two links exist as frozen machine types; binding, handle
//! and adapter here are internal restricted representations. A handle says
//! *which* resource and up to which capability ceiling; it is never itself
//! an EffectGrant (v6 §5.2 L728). The adapter enforces both.

use crate::intent::ExactEffectIntent;
use af_effect::EffectOperationRef;
use std::collections::BTreeMap;

/// Deployment/run binding of a declared IR resource slot to a logical
/// resource identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBinding {
    pub requirement_port_no: u32,
    pub logical: crate::intent::LogicalResourceIdentity,
    /// Opaque adapter contract id the handle must be issued through.
    pub adapter_contract: String,
}

/// Handle lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleState {
    Active,
    Revoked,
    Expired,
}

/// A scoped, attenuated, opaque resource handle (v6 §24.13 L4535).
/// Contains a logical identity, type, adapter contract and a capability
/// ceiling — never raw credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceHandle {
    pub handle_id: String,
    pub run_id: String,
    pub epoch: u64,
    pub scope_key: String,
    pub attempt_id: String,
    pub binding: ResourceBinding,
    /// Capability ceiling: the complete set of operations this handle
    /// permits, each with the scope it may act on (narrower-or-equal).
    pub ceiling: Vec<CapabilityCeiling>,
    pub state: HandleState,
    /// Information-flow / residency constraints (opaque tags enforced by
    /// the info-flow facet; recorded here as exact string tags).
    pub flow_constraints: Vec<String>,
    /// Attenuation chain: parent handle ids this was derived from (a child
    /// handle never adds capability).
    pub attenuation_chain: Vec<String>,
}

/// One operation-level capability entry on a handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityCeiling {
    pub operation: EffectOperationRef,
    /// Scope this operation is valid for (must be a superset binding of the
    /// intent's narrower scope).
    pub scope: BTreeMap<String, String>,
}

/// Resource facet denials (confused-deputy vectors, SPEC P8 §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceDenial {
    /// No handle presented for the intent's resource port.
    MissingHandle { port_no: u32 },
    /// Handle belongs to another Run/Epoch.
    RunMismatch { expected: String, actual: String },
    /// Handle belongs to another attempt (or scope).
    AttemptMismatch { expected: String, actual: String },
    /// Handle operation ceiling does not include the requested operation.
    OperationOutsideCeiling { operation: String },
    /// The intent's scope is narrower than... no: the ceiling scope does not
    /// cover the requested scope (missing key or different exact value).
    ScopeNotCovered { key: String },
    /// Handle points at a different logical resource than the grant/intent.
    ResourceIdentityMismatch,
    /// Handle is revoked/expired.
    HandleInactive { state: HandleState },
    /// Handle requires a different adapter contract.
    AdapterMismatch { expected: String, actual: String },
}

impl ResourceHandle {
    /// The resource facet gate: run/attempt binding, operation ceiling,
    /// exact scope coverage, identity match, active state, adapter.
    pub fn check(
        &self,
        intent: &ExactEffectIntent,
        adapter_contract: &str,
    ) -> Result<(), ResourceDenial> {
        if self.run_id != intent.run.run_id || self.epoch != intent.run.epoch.0 {
            return Err(ResourceDenial::RunMismatch {
                expected: intent.run.run_id.clone(),
                actual: self.run_id.clone(),
            });
        }
        if self.attempt_id != intent.attempt.0 || self.scope_key != intent.scope_key {
            return Err(ResourceDenial::AttemptMismatch {
                expected: intent.attempt.0.clone(),
                actual: self.attempt_id.clone(),
            });
        }
        if self.state != HandleState::Active {
            return Err(ResourceDenial::HandleInactive { state: self.state });
        }
        if self.binding.adapter_contract != adapter_contract {
            return Err(ResourceDenial::AdapterMismatch {
                expected: self.binding.adapter_contract.clone(),
                actual: adapter_contract.to_owned(),
            });
        }
        if self.binding.logical != intent.resource {
            return Err(ResourceDenial::ResourceIdentityMismatch);
        }
        let covered =
            self.ceiling.iter().any(|cap| {
                cap.operation == intent.operation
                    && intent.resource.scope.iter().all(|(key, value)| {
                        cap.scope.get(key).is_some_and(|allowed| allowed == value)
                    })
            });
        if !covered {
            // Distinguish op-not-present from scope-not-covered for clearer
            // test evidence.
            let op_present = self
                .ceiling
                .iter()
                .any(|cap| cap.operation == intent.operation);
            if !op_present {
                return Err(ResourceDenial::OperationOutsideCeiling {
                    operation: format!("{}/{}", intent.operation.catalog, intent.operation.name),
                });
            }
            let missing = intent
                .resource
                .scope
                .iter()
                .find(|(key, value)| {
                    self.ceiling
                        .iter()
                        .filter(|cap| cap.operation == intent.operation)
                        .all(|cap| cap.scope.get(*key) != Some(value))
                })
                .map(|(key, _)| key.clone())
                .unwrap_or_default();
            return Err(ResourceDenial::ScopeNotCovered { key: missing });
        }
        Ok(())
    }

    /// Attenuates to a strictly-subset ceiling (child handles never add).
    /// Fails if the requested ceiling includes an operation not present here.
    pub fn attenuate(
        &self,
        new_handle_id: String,
        new_attempt_id: String,
        new_scope_key: String,
        allowed: &[EffectOperationRef],
    ) -> Result<ResourceHandle, ResourceDenial> {
        for op in allowed {
            if !self.ceiling.iter().any(|cap| &cap.operation == op) {
                return Err(ResourceDenial::OperationOutsideCeiling {
                    operation: format!("{}/{}", op.catalog, op.name),
                });
            }
        }
        let mut chain = self.attenuation_chain.clone();
        chain.push(self.handle_id.clone());
        let ceiling = self
            .ceiling
            .iter()
            .filter(|cap| allowed.contains(&cap.operation))
            .cloned()
            .collect();
        Ok(ResourceHandle {
            handle_id: new_handle_id,
            run_id: self.run_id.clone(),
            epoch: self.epoch,
            scope_key: new_scope_key,
            attempt_id: new_attempt_id,
            binding: self.binding.clone(),
            ceiling,
            state: HandleState::Active,
            flow_constraints: self.flow_constraints.clone(),
            attenuation_chain: chain,
        })
    }

    pub fn revoke(&mut self) {
        self.state = HandleState::Revoked;
    }
}

/// TEST-only fake resource adapter factory: issues handles for a deployment
/// binding with an explicit capability ceiling. No physical resource,
/// connection or secret exists behind it (SPEC P8 §5.4).
pub struct FakeResourceAdapter;

impl FakeResourceAdapter {
    /// Issues one handle bound to exactly the binding/ceiling given.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn issue(
        handle_id: String,
        run_id: String,
        epoch: u64,
        scope_key: String,
        attempt_id: String,
        binding: ResourceBinding,
        ceiling: Vec<CapabilityCeiling>,
        flow_constraints: Vec<String>,
    ) -> ResourceHandle {
        ResourceHandle {
            handle_id,
            run_id,
            epoch,
            scope_key,
            attempt_id,
            binding,
            ceiling,
            state: HandleState::Active,
            flow_constraints,
            attenuation_chain: Vec::new(),
        }
    }
}
