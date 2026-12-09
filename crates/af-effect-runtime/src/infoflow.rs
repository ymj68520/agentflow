//! Runtime Information Flow enforcement (v6 §9, §22.14, §24.14;
//! SPEC P8 §9): the two flow kinds are checked independently against the
//! frozen static `check_flow` judgment, with the *actual* lineage summary
//! computed from the provenance DAG. Required declassification/endorsement
//! is only satisfied by an authorized privileged-transformation node with
//! evidence — sanitization or schema validation never counts (v6 §9.6).

use crate::grant::InfoFlowEnforcer;
use crate::identity::ProvenanceNodeId;
use crate::intent::ExactEffectIntent;
use crate::lineage::{LineageError, LineageKind, ProvenanceStore};
use af_flow::{
    ConfidentialityLabelRef, FlowConstraint, FlowKind, FlowProof, FlowSink, FlowSourceRef,
    InformationFlowContract, InstructionAuthority, SourceCategory, StaticInformationSummary,
    TaintRef, canonical::check_flow,
};
use std::collections::BTreeSet;

/// Registry of contracts authorized to perform privileged transformations
/// (the capability itself must come from the component contract; this set
/// only records which produced_by identities are endorsed to do so).
#[derive(Debug, Clone, Default)]
pub struct TrustedTransforms {
    declassifiers: BTreeSet<String>,
    endorsers: BTreeSet<String>,
}

impl TrustedTransforms {
    pub fn allow_declassify(&mut self, contract: impl Into<String>) {
        self.declassifiers.insert(contract.into());
    }

    pub fn allow_endorse(&mut self, contract: impl Into<String>) {
        self.endorsers.insert(contract.into());
    }
}

/// The declared flow ceiling of one component (lifted from its frozen
/// component-contract information-flow sub-contract).
#[derive(Debug, Clone)]
pub struct DeclaredFlow {
    pub restrictions: Vec<ConfidentialityLabelRef>,
    pub constraints: Vec<FlowConstraint>,
}

/// The runtime info-flow gate over a provenance store.
pub struct InfoFlowGate<'a> {
    pub catalogs: &'a af_flow::FlowCatalogs,
    pub declared: &'a DeclaredFlow,
    pub lineage: &'a ProvenanceStore,
    pub transforms: &'a TrustedTransforms,
}

#[derive(Debug)]
pub struct InfoFlowError(pub String);

impl std::fmt::Display for InfoFlowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl InfoFlowGate<'_> {
    fn actual_summary(
        &self,
        intent: &ExactEffectIntent,
    ) -> Result<StaticInformationSummary, InfoFlowError> {
        let mut sources = Vec::new();
        let mut taints: Vec<TaintRef> = Vec::new();
        let mut labels: Vec<ConfidentialityLabelRef> = Vec::new();
        let mut authority = InstructionAuthority::Platform;
        let mut unknown = false;
        for node_id in &intent.provenance {
            let root = ProvenanceNodeId(node_id.clone());
            // Taints/authority/unknown come from the transitive closure;
            // a privileged transform legitimately removed a confidentiality
            // label, so labels come from the transform node's OWN set, not
            // its parents (the removed label is checked separately by
            // `has_privileged_transform`).
            let closure = self
                .lineage
                .closure(&root)
                .map_err(|e| InfoFlowError(format!("lineage closure failed: {e:?}")))?;
            for taint in closure.taints {
                if !taints.contains(&taint) {
                    taints.push(taint);
                }
            }
            authority = authority.min(closure.authority);
            unknown |= closure.influence_unknown;
            let listed = self
                .lineage
                .get(&root)
                .ok_or_else(|| InfoFlowError(format!("missing provenance node {node_id}")))?;
            for label in &listed.labels {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
            // Source categories: walk the DAG; transform/derivation nodes
            // are transparent and contribute none; their parents do.
            let mut stack = vec![root.clone()];
            while let Some(id) = stack.pop() {
                let node = self
                    .lineage
                    .get(&id)
                    .ok_or_else(|| InfoFlowError(format!("missing provenance node {}", id.0)))?;
                let category = match node.kind {
                    LineageKind::ResourceRead
                    | LineageKind::MemoryRead
                    | LineageKind::SignalPayload
                    | LineageKind::ArtifactImport => Some(SourceCategory::ResourceRequirement(
                        intent.resource.requirement_port_no,
                    )),
                    LineageKind::WorkflowInput
                    | LineageKind::TaskOutput
                    | LineageKind::SubflowOutput => Some(SourceCategory::WorkflowInput(0)),
                    LineageKind::ExpressionDerivation
                    | LineageKind::ModelOutput
                    | LineageKind::Declassification
                    | LineageKind::Endorsement => None,
                };
                if let Some(category) = category {
                    let source = FlowSourceRef { category };
                    if !sources.contains(&source) {
                        sources.push(source);
                    }
                }
                stack.extend(node.parents.iter().cloned());
            }
        }
        if sources.is_empty() {
            sources.push(FlowSourceRef {
                category: SourceCategory::UnknownExternal,
            });
            unknown = true;
        }
        Ok(StaticInformationSummary {
            sources,
            taints,
            instruction_authority: authority,
            influence_unknown: unknown,
        })
    }

    /// Finds a privileged transformation node in the closure that removes
    /// `required_label` (declassification) or raises integrity (endorsement).
    fn has_privileged_transform(
        &self,
        intent: &ExactEffectIntent,
        kind: LineageKind,
        authorized: &BTreeSet<String>,
        removed_label: Option<&ConfidentialityLabelRef>,
    ) -> bool {
        for node_id in &intent.provenance {
            let mut stack = vec![ProvenanceNodeId(node_id.clone())];
            while let Some(id) = stack.pop() {
                let Some(node) = self.lineage.get(&id) else {
                    continue;
                };
                if node.kind == kind {
                    let by_authorized = authorized.contains(&node.produced_by);
                    let with_evidence = node.evidence_ref.is_some();
                    let label_ok = match (kind, removed_label) {
                        (LineageKind::Declassification, Some(label)) => {
                            // The transformed node must no longer carry the
                            // label; its parents did.
                            !node.labels.contains(label)
                        }
                        _ => true,
                    };
                    if by_authorized && with_evidence && label_ok {
                        return true;
                    }
                }
                stack.extend(node.parents.iter().cloned());
            }
        }
        false
    }

    fn check_kind(
        &self,
        intent: &ExactEffectIntent,
        summary: &StaticInformationSummary,
        kind: FlowKind,
    ) -> Result<(), InfoFlowError> {
        let sink = FlowSink::ExternalEffect(intent.operation.clone());
        let contract = InformationFlowContract {
            confidentiality_restrictions: self.declared.restrictions.clone(),
            summary: summary.clone(),
            flow_constraints: self.declared.constraints.clone(),
        };
        match check_flow(&contract, kind, &sink, self.catalogs) {
            Ok(FlowProof::ProvenWithinDeclaredCeiling) => Ok(()),
            Ok(FlowProof::RequiresTrustedTransformation {
                requires_declassification,
                requires_endorsement,
            }) => {
                if requires_declassification {
                    // Each carried confidential restriction must have been
                    // removed by an authorized declassification node.
                    for label in &contract.confidentiality_restrictions {
                        let removed = self.has_privileged_transform(
                            intent,
                            LineageKind::Declassification,
                            &self.transforms.declassifiers,
                            Some(label),
                        );
                        if !removed {
                            return Err(InfoFlowError(format!(
                                "data egress of {}/{} requires authorized declassification",
                                label.catalog, label.name
                            )));
                        }
                    }
                }
                if requires_endorsement
                    && !self.has_privileged_transform(
                        intent,
                        LineageKind::Endorsement,
                        &self.transforms.endorsers,
                        None,
                    )
                {
                    return Err(InfoFlowError(
                        "decision influence requires authorized endorsement".to_owned(),
                    ));
                }
                // If only one half was required and satisfied, the other is
                // vacuous.
                if !requires_declassification && !requires_endorsement {
                    return Err(InfoFlowError(
                        "unproven information flow without required transformation".to_owned(),
                    ));
                }
                Ok(())
            }
            Ok(FlowProof::Unproven) => Err(InfoFlowError(format!(
                "information flow {kind:?} to {} is not declared",
                intent.operation.name
            ))),
            Err(error) => Err(InfoFlowError(error.to_string())),
        }
    }
}

impl InfoFlowEnforcer for InfoFlowGate<'_> {
    fn check(&self, intent: &ExactEffectIntent) -> Result<(), String> {
        let summary = self.actual_summary(intent).map_err(|error| error.0)?;
        // The frozen catalog classifies the sink; the two flow kinds are
        // distinct — a decision-capable mutation checks decision
        // influence, a plain egress sink checks data egress. An unknown
        // sink is never allowed.
        match self
            .catalogs
            .sink_classification(&intent.operation.catalog, &intent.operation.name)
        {
            af_flow::SinkClassification::DecisionCapable => self
                .check_kind(intent, &summary, FlowKind::DecisionInfluence)
                .map_err(|error| error.0),
            af_flow::SinkClassification::Plain => self
                .check_kind(intent, &summary, FlowKind::DataEgress)
                .map_err(|error| error.0),
            af_flow::SinkClassification::Unknown => Err(format!(
                "effect sink {}/{} is not a declared flow sink",
                intent.operation.catalog, intent.operation.name
            )),
        }
    }
}

/// Whole-DAG check: no node self-elevates instruction authority above its
/// parents (external/web/email/MCP content can never be a system
/// instruction). Model outputs are pinned at ExternalData at creation.
pub fn validate_instruction_authority(store: &ProvenanceStore) -> Result<(), LineageError> {
    // The construction API already pins authority; this walks every node
    // once for defense in depth (test fixture stores included).
    let ids: Vec<ProvenanceNodeId> = store.all_ids();
    for id in ids {
        let node = store.get(&id).expect("enumerated node exists");
        if node.kind == LineageKind::ModelOutput
            && node.authority != InstructionAuthority::ExternalData
        {
            return Err(LineageError::ContentConflict {
                id: "model output cannot carry instruction authority".to_owned(),
            });
        }
        if !node.parents.is_empty() {
            let min_parent = store
                .closure(&node.parents[0])
                .map(|closure| closure.authority)?;
            if node.authority > min_parent && node.kind != LineageKind::Endorsement {
                return Err(LineageError::ContentConflict {
                    id: "instruction authority self-elevated without endorsement".to_owned(),
                });
            }
        }
    }
    Ok(())
}
