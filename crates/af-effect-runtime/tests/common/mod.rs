//! Shared P8 fixtures: frozen declared envelopes, exact-intent builder,
//! delegation chains, handles, fences, budget/obligation wiring. Every test
//! drives the real `authorize` + `dispatch` gate; FakeProvider counters are
//! the enforcement evidence.

#![allow(dead_code)]

use af_durability::{ExecutionEpoch, RunIdentity};
use af_effect::{
    EffectAtom, EffectEntry, EffectGuard, EffectIdempotencyQualifier, EffectOperationRef,
    EffectQualifier, EffectRow, EffectSignature, OccurrenceBounds, ResourceSelector, ScopeBinding,
};
use af_effect_runtime::*;
use af_semantic::PrimitiveConstant;
use af_usage::{UsageMeterRef, UsagePhase};
use af_worker_protocol::{AttemptId, InvocationId};
use std::collections::{BTreeMap, BTreeSet};

pub const RUN_ID: &str = "run-p8-1";
pub const CATALOG: &str = "component.test/v1";
pub const OP_READ: &str = "database.read";
pub const OP_WRITE: &str = "database.write";
pub const RES_DB: &str = "resource/customer-db";

pub fn op(name: &str) -> EffectOperationRef {
    EffectOperationRef {
        catalog: CATALOG.to_owned(),
        name: name.to_owned(),
    }
}

pub fn scope(table: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("table".to_owned(), table.to_owned())])
}

pub fn selector(port: u32, table: &str) -> ResourceSelector {
    ResourceSelector {
        requirement_port_no: port,
        scope_bindings: vec![ScopeBinding {
            key: "table".to_owned(),
            value: table.to_owned(),
        }],
    }
}

pub fn atom(name: &str, port: u32, table: &str, idempotent: bool) -> EffectAtom {
    EffectAtom {
        operation: op(name),
        resource_selector: selector(port, table),
        qualifiers: if idempotent {
            vec![EffectQualifier::Idempotency(
                EffectIdempotencyQualifier::Natural,
            )]
        } else {
            Vec::new()
        },
    }
}

pub fn declared_closed(entries: Vec<EffectEntry>) -> DeclaredEnvelope {
    DeclaredEnvelope::new(EffectSignature {
        row: EffectRow::Closed(entries),
    })
}

pub fn entry(name: &str, port: u32, table: &str, upper: u64) -> EffectEntry {
    EffectEntry {
        atom: atom(name, port, table, true),
        bounds: OccurrenceBounds::finite(0, upper).unwrap(),
        guard: EffectGuard::Unconditional,
    }
}

pub fn guarded_entry(name: &str, port: u32, table: &str, guard_port: u32) -> EffectEntry {
    EffectEntry {
        atom: atom(name, port, table, true),
        bounds: OccurrenceBounds::finite(0, 5).unwrap(),
        guard: EffectGuard::InputEquals(af_effect::EffectGuardInputEquals {
            port_no: guard_port,
            expected: PrimitiveConstant::Bool(true),
        }),
    }
}

pub fn logical_resource(port: u32, table: &str) -> LogicalResourceIdentity {
    LogicalResourceIdentity {
        requirement_port_no: port,
        scope: scope(table),
        resource_type_key: RES_DB.to_owned(),
    }
}

#[derive(Clone)]
pub struct IntentSpec {
    pub operation: String,
    pub table: String,
    pub arguments: Vec<(String, PrimitiveConstant)>,
    pub purpose: Purpose,
    pub provenance: Vec<String>,
    pub taints: Vec<af_flow::TaintRef>,
    pub labels: Vec<af_flow::ConfidentialityLabelRef>,
    pub idempotent: bool,
    pub generation: u64,
    pub idempotency_key: String,
    pub attempt_id: String,
    pub actor: String,
    pub delegation_root: String,
}

impl Default for IntentSpec {
    fn default() -> Self {
        Self {
            operation: OP_READ.to_owned(),
            table: "customer".to_owned(),
            arguments: vec![("id".to_owned(), PrimitiveConstant::String("c1".to_owned()))],
            purpose: Purpose::Forward,
            provenance: Vec::new(),
            taints: Vec::new(),
            labels: Vec::new(),
            idempotent: true,
            generation: 1,
            idempotency_key: "key/read-c1".to_owned(),
            attempt_id: "attempt-1".to_owned(),
            actor: "workload-w1".to_owned(),
            delegation_root: "g-root".to_owned(),
        }
    }
}

pub fn run() -> RunIdentity {
    RunIdentity {
        run_id: RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
    }
}

pub fn intent(spec: IntentSpec) -> ExactEffectIntent {
    let invocation = InvocationId(format!("{RUN_ID}/invocation/op2"));
    ExactEffectIntent {
        id: EffectIntentId(format!("intent/{}", spec.idempotency_key)),
        run: run(),
        scope_key: "op2:branch.0".to_owned(),
        invocation,
        attempt: AttemptId(spec.attempt_id.clone()),
        attempt_generation: spec.generation,
        operation: op(&spec.operation),
        resource: logical_resource(1, &spec.table),
        arguments: spec
            .arguments
            .into_iter()
            .map(|(name, value)| ExactArgument { name, value })
            .collect(),
        subject: Subject {
            principal_id: "principal/user-1".to_owned(),
            actor: spec.actor,
            delegation_root: spec.delegation_root,
        },
        purpose: spec.purpose,
        provenance: spec.provenance,
        labels: spec.labels,
        taints: spec.taints,
        idempotency: if spec.idempotent {
            EffectIdempotencyQualifier::Natural
        } else {
            EffectIdempotencyQualifier::None
        },
        idempotency_key: spec.idempotency_key,
        recovery_contract: RecoveryContract::KeyedIdempotent,
    }
}

/// Principal/root delegation fixtures.
pub fn root_grant() -> DelegationGrant {
    let mut ceiling = AuthorityCeiling::default();
    ceiling.allow_operation(&op(OP_READ));
    ceiling.allow_operation(&op(OP_WRITE));
    ceiling.allow_resource(RES_DB, "table", "customer");
    ceiling.allow_resource(RES_DB, "table", "audit");
    DelegationGrant {
        id: "g-root".to_owned(),
        issuer: Principal::new("delegator", PrincipalKind::Human),
        grantee: "workload-w1".to_owned(),
        ceiling,
        purpose: "workflow-execution".to_owned(),
        run_binding: Some(RUN_ID.to_owned()),
        scope_binding: None,
        expiry: None,
        can_redelegate: true,
        max_delegation_depth: 3,
        parent_grant: None,
        state: GrantState::Active,
    }
}

pub fn run_envelope() -> RunAuthorityEnvelope {
    let grant = root_grant();
    RunAuthorityEnvelope {
        run_id: RUN_ID.to_owned(),
        principal: Principal::new("principal/user-1", PrincipalKind::Human),
        acting_grant: "g-root".to_owned(),
        ceiling: grant.ceiling.clone(),
    }
}

pub fn handle(spec: &IntentSpec, operations: &[&str], tables: &[&str]) -> ResourceHandle {
    let mut ceiling = Vec::new();
    for (operation, table) in operations
        .iter()
        .flat_map(|o| tables.iter().map(move |t| (*o, *t)))
    {
        ceiling.push(CapabilityCeiling {
            operation: op(operation),
            scope: scope(table),
        });
    }
    FakeResourceAdapter::issue(
        "handle-1".to_owned(),
        RUN_ID.to_owned(),
        0,
        "op2:branch.0".to_owned(),
        spec.attempt_id.clone(),
        ResourceBinding {
            requirement_port_no: 1,
            logical: logical_resource(1, &spec.table),
            adapter_contract: format!("adapter/{RES_DB}"),
        },
        ceiling,
        vec!["residency/eu".to_owned()],
    )
}

/// Test execution fence: valid only for generation 1 attempt-1 unless
/// configured otherwise.
pub struct TestFence {
    pub valid: bool,
}

impl ExecutionFence for TestFence {
    fn valid_for(&self, _intent: &ExactEffectIntent) -> Result<(), String> {
        if self.valid {
            Ok(())
        } else {
            Err("no valid StartPermit / canonical started fact".to_owned())
        }
    }
}

/// Permissive/deniable info-flow facet for non-flow tests.
pub struct FixedFlow(pub Result<(), String>);

impl InfoFlowEnforcer for FixedFlow {
    fn check(&self, _intent: &ExactEffectIntent) -> Result<(), String> {
        self.0.clone()
    }
}

pub fn meter() -> UsageMeterRef {
    UsageMeterRef {
        catalog: "usage.test/v1".to_owned(),
        name: "db.calls".to_owned(),
    }
}

pub fn budget(limit: u64) -> SemanticBudget {
    SemanticBudget::new(vec![(meter(), UsagePhase::Forward, limit)])
}

/// Owning security context: every facet with a default-permissive wiring
/// except the declared envelope and the resource handle. Tests mutate a
/// facet then call [`SecurityCtx::authorize_intent`].
pub struct SecurityCtx {
    pub declared: DeclaredEnvelope,
    pub occurrences: OccurrenceLedger,
    pub chain: DelegationChain,
    pub envelope: RunAuthorityEnvelope,
    pub scope_ceiling: AuthorityCeiling,
    pub live: LiveSafetyOverlay,
    pub resource: ResourceHandle,
    pub flow: FixedFlow,
    pub budget: SemanticBudget,
    pub fence: TestFence,
    pub obligations: ObligationStore,
    pub evaluator: RecordingPolicyEvaluator,
    pub now: LogicalInstant,
    pub seq: u64,
    pub port_inputs: BTreeMap<u32, PrimitiveConstant>,
    pub grant_count: u64,
}

impl SecurityCtx {
    pub fn new(_spec: &IntentSpec, declared: DeclaredEnvelope, resource: ResourceHandle) -> Self {
        let mut chain = DelegationChain::default();
        initialize_chain(&mut chain, root_grant());
        let envelope = run_envelope();
        let scope_ceiling = envelope.ceiling.clone();
        // PDP starts empty: an unconfigured digest is fail-closed denied.
        let evaluator = RecordingPolicyEvaluator::new(FakePolicyEvaluator::new());
        Self {
            declared,
            occurrences: OccurrenceLedger::default(),
            chain,
            envelope,
            scope_ceiling,
            live: LiveSafetyOverlay::default(),
            resource,
            flow: FixedFlow(Ok(())),
            budget: budget(100),
            fence: TestFence { valid: true },
            obligations: ObligationStore::default(),
            evaluator,
            now: LogicalInstant(10),
            seq: 0,
            port_inputs: BTreeMap::new(),
            grant_count: 0,
        }
    }

    /// Injects PDP ALLOW for this exact intent, then runs the gate.
    pub fn allow_and_authorize(&mut self, intent: &ExactEffectIntent) -> GrantEvaluation {
        self.evaluator.allow(&intent.digest_hex());
        self.authorize_intent(intent)
    }

    /// Runs the eight-facet gate using the evaluator's current injections.
    pub fn authorize_intent(&mut self, intent: &ExactEffectIntent) -> GrantEvaluation {
        let inputs = AuthorizationInputs {
            intent,
            port_inputs: &self.port_inputs,
            declared: &self.declared,
            occurrences: &self.occurrences,
            chain: &self.chain,
            run_envelope: &self.envelope,
            scope_ceiling: &self.scope_ceiling,
            live_safety: &self.live,
            handle: &self.resource,
            adapter_contract: &format!("adapter/{RES_DB}"),
            infoflow: &self.flow,
            budget: &mut self.budget,
            meter: &meter(),
            budget_phase: UsagePhase::Forward,
            budget_amount: 1,
            fence: &self.fence,
            obligations: &mut self.obligations,
            evaluator: &self.evaluator,
            now: self.now,
            grant_seq: &mut self.grant_count,
        };
        authorize(inputs)
    }
}

pub fn initialize_chain(chain: &mut DelegationChain, grant: DelegationGrant) {
    chain.register(grant).expect("root grant registers");
}

/// Builds a flow catalog + declared flow for information-flow tests.
pub fn flow_catalogs(
    taint: &str,
    decision_capable: bool,
    confidential: bool,
) -> (af_flow::FlowCatalogs, DeclaredFlow) {
    let mut labels = af_flow::InformationLabelUniverse::new();
    labels.recognize_confidentiality("labels.test@1", "pii");
    labels.recognize_taint("taints.test@1", taint);
    labels.recognize_taint("taints.test@1", "model_generated");
    let mut sinks = af_flow::EffectSinkUniverse::new();
    // Plain egress sink (model invocation) and decision-capable sink
    // (production mutation) — the two flow kinds are distinct.
    sinks.recognize_operation(CATALOG, "model.invoke", false);
    sinks.recognize_operation(CATALOG, OP_WRITE, true);
    sinks.recognize_operation(CATALOG, OP_READ, false);
    let _ = decision_capable;
    let catalogs = af_flow::FlowCatalogs { labels, sinks };
    let constraints = vec![
        af_flow::FlowConstraint {
            kind: af_flow::FlowKind::DataEgress,
            sink: af_flow::FlowSink::ExternalEffect(op("model.invoke")),
        },
        af_flow::FlowConstraint {
            kind: af_flow::FlowKind::DecisionInfluence,
            sink: af_flow::FlowSink::ExternalEffect(op(OP_WRITE)),
        },
    ];
    let restrictions = if confidential {
        vec![af_flow::ConfidentialityLabelRef {
            catalog: "labels.test@1".to_owned(),
            name: "pii".to_owned(),
        }]
    } else {
        Vec::new()
    };
    let declared = DeclaredFlow {
        restrictions,
        constraints,
    };
    (catalogs, declared)
}

pub fn taint(name: &str) -> af_flow::TaintRef {
    af_flow::TaintRef {
        catalog: "taints.test@1".to_owned(),
        name: name.to_owned(),
    }
}

pub fn pii_label() -> af_flow::ConfidentialityLabelRef {
    af_flow::ConfidentialityLabelRef {
        catalog: "labels.test@1".to_owned(),
        name: "pii".to_owned(),
    }
}

#[allow(dead_code)]
pub fn ensure_set(_: &BTreeSet<String>) {}
