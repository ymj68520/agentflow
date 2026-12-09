//! Typed model mirroring the frozen ComponentContract AFIDL module.

use af_effect::{EffectAtom, EffectOperationRef, OccurrenceBounds};
use af_execution::ExecutionRequirements;
use af_failure::FailureRow;
use af_flow::{FlowKind, InformationFlowContract};
use af_recovery::RecoveryContract;
use af_resource::ResourceRequirementRow;
use af_semantic::TypeSchemaRef;
use af_usage::UsageSignature;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentIdentity {
    pub catalog: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentInputPort {
    pub port_no: u32,
    #[serde(rename = "type")]
    pub type_ref: TypeSchemaRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentOutputPort {
    pub port_no: u32,
    #[serde(rename = "type")]
    pub type_ref: TypeSchemaRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectFlowPartition {
    pub operation: EffectOperationRef,
    pub kind: FlowKind,
    pub allowed_effects: Vec<EffectAtom>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryActionKind {
    Reconciliation,
    Compensation,
}

impl RecoveryActionKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reconciliation => "reconciliation",
            Self::Compensation => "compensation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryActionIdentity {
    pub forward_effect: EffectAtom,
    pub action_kind: RecoveryActionKind,
    pub action_effect: EffectAtom,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryActionBinding {
    pub identity: RecoveryActionIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryUsageBinding {
    pub action: RecoveryActionIdentity,
    pub activations_per_forward: OccurrenceBounds,
    pub attempts_per_activation: OccurrenceBounds,
    pub per_attempt_usage: UsageSignature,
}

/// The closed thirteen-field semantic contract body. Publication and
/// implementation coordinates intentionally do not appear here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentContract {
    pub component_identity: ComponentIdentity,
    pub inputs: Vec<ComponentInputPort>,
    pub outputs: Vec<ComponentOutputPort>,
    pub failures: FailureRow,
    pub effects: af_effect::EffectSignature,
    pub resources: ResourceRequirementRow,
    pub information_flow: InformationFlowContract,
    pub usage: UsageSignature,
    pub recovery: RecoveryContract,
    pub execution: ExecutionRequirements,
    pub effect_flow_partitions: Vec<EffectFlowPartition>,
    pub recovery_action_bindings: Vec<RecoveryActionBinding>,
    pub recovery_usage_bindings: Vec<RecoveryUsageBinding>,
}

/// Parsing and deserialization target before canonicalization/proof.
pub type RawComponentContract = ComponentContract;

/// A `ComponentIdentity` is a **Stable Logical Identity**: the exact,
/// case-sensitive `(catalog, name)` logical owner of a contract (phase-04b0b
/// B0B-D1). It is never a content digest: the contract digest pins canonical
/// body bytes under the frozen `component-contract` HashV1 domain and lives
/// in a separate field (`contract_digest`), not in the identity itself.
impl af_core::identity::IdentityCategory for ComponentIdentity {
    type Category = af_core::identity::StableLogical;
}

#[cfg(test)]
mod identity_category_tests {
    use super::ComponentIdentity;

    #[test]
    fn component_identity_is_a_stable_logical_identity() {
        use af_core::identity::{StableLogical, category_name, require_category};

        let identity = ComponentIdentity {
            catalog: "agentflow.examples@1".into(),
            name: "echo.upper".into(),
        };
        assert_eq!(require_category::<StableLogical, _>(&identity), &identity);
        assert_eq!(category_name::<ComponentIdentity>(), "stable-logical");

        // The logical coordinates are not HashV1 domain strings.
        assert!(af_core::DigestDomain::from_registry_name(&identity.name).is_err());
        assert!(af_core::DigestDomain::from_registry_name(&identity.catalog).is_err());
    }
}
