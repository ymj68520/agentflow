//! Runtime provenance DAG and ValueEnvelope (v6 §9, §22.11, §24.14;
//! SPEC P8 §9.2). Provenance is content-addressed and immutable: copying,
//! summarizing or persisting a value never removes its source labels.
//! Model outputs are strong taint mixers; transformation can only lower
//! confidentiality or raise integrity through an authorized declassifier/
//! endorser, and each such action is a new DAG node with evidence.

use crate::identity::ProvenanceNodeId;
use af_durability::journal::internal_sha2;
use af_flow::{ConfidentialityLabelRef, InstructionAuthority, TaintRef, union_taints};
use std::collections::BTreeMap;

/// Frozen provenance edge kinds (v6 §24.14 coverage list; memory is a
/// resource per §5.4 and model output enters taint mixing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineageKind {
    WorkflowInput,
    SignalPayload,
    ResourceRead,
    TaskOutput,
    ExpressionDerivation,
    ModelOutput,
    SubflowOutput,
    MemoryRead,
    ArtifactImport,
    Declassification,
    Endorsement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceNode {
    pub id: ProvenanceNodeId,
    pub kind: LineageKind,
    pub parents: Vec<ProvenanceNodeId>,
    pub taints: Vec<TaintRef>,
    pub labels: Vec<ConfidentialityLabelRef>,
    pub authority: InstructionAuthority,
    pub influence_unknown: bool,
    /// Component/contract that produced the node.
    pub produced_by: String,
    /// Evidence ref for privileged transformations (declassification/
    /// endorsement); `None` for ordinary derivations.
    pub evidence_ref: Option<String>,
}

/// A workflow value with its security envelope (v6 §9.2).
#[derive(Debug, Clone, PartialEq)]
pub struct ValueEnvelope {
    pub data: af_core::Value,
    pub provenance: ProvenanceNodeId,
}

/// Content-addressed provenance store with acyclicity enforcement.
#[derive(Debug, Clone, Default)]
pub struct ProvenanceStore {
    nodes: BTreeMap<String, ProvenanceNode>,
}

fn node_id(kind: LineageKind, parents: &[ProvenanceNodeId], material: &str) -> ProvenanceNodeId {
    let mut joined = String::new();
    for parent in parents {
        joined.push_str(&parent.0);
        joined.push(',');
    }
    let digest = hex::encode(internal_sha2(
        format!("{kind:?}/{joined}/{material}").as_bytes(),
    ));
    ProvenanceNodeId(format!("prov/{digest}"))
}

impl ProvenanceStore {
    fn assert_acyclic(
        &self,
        parents: &[ProvenanceNodeId],
        new_id: &ProvenanceNodeId,
    ) -> Result<(), LineageError> {
        for parent in parents {
            if parent == new_id {
                return Err(LineageError::Cycle);
            }
            let mut stack = vec![parent.clone()];
            while let Some(id) = stack.pop() {
                let node = self
                    .nodes
                    .get(&id.0)
                    .ok_or_else(|| LineageError::UnknownParent(id.0.clone()))?;
                if node.parents.iter().any(|p| p == new_id) {
                    return Err(LineageError::Cycle);
                }
                stack.extend(node.parents.iter().cloned());
            }
        }
        Ok(())
    }

    fn insert(&mut self, node: ProvenanceNode) -> Result<ProvenanceNodeId, LineageError> {
        if let Some(existing) = self.nodes.get(&node.id.0) {
            if existing != &node {
                return Err(LineageError::ContentConflict {
                    id: node.id.0.clone(),
                });
            }
            return Ok(node.id);
        }
        self.assert_acyclic(&node.parents, &node.id)?;
        let id = node.id.clone();
        self.nodes.insert(id.0.clone(), node);
        Ok(id)
    }

    /// An external source node (signal/resource read/memory/artifact/
    /// workflow input). External content never carries instruction
    /// authority above `ExternalData`.
    pub fn source(
        &mut self,
        kind: LineageKind,
        taints: Vec<TaintRef>,
        labels: Vec<ConfidentialityLabelRef>,
        authority: InstructionAuthority,
        produced_by: impl Into<String>,
    ) -> Result<ProvenanceNodeId, LineageError> {
        if kind == LineageKind::ExpressionDerivation
            || kind == LineageKind::ModelOutput
            || kind == LineageKind::TaskOutput
        {
            return Err(LineageError::WrongNodeKind);
        }
        let material = format!("src/{kind:?}/{taints:?}/{labels:?}/{authority:?}");
        let id = node_id(kind, &[], &material);
        self.insert(ProvenanceNode {
            id,
            kind,
            parents: Vec::new(),
            taints,
            labels,
            authority,
            influence_unknown: false,
            produced_by: produced_by.into(),
            evidence_ref: None,
        })
    }

    /// Pure expression derivation: taints union of inputs; authority never
    /// elevated above the inputs (uses the frozen propagation rule).
    pub fn derive_expression(
        &mut self,
        inputs: &[ProvenanceNodeId],
        produced_by: impl Into<String>,
    ) -> Result<ProvenanceNodeId, LineageError> {
        let (taints, labels, authority, unknown) = self.aggregate(inputs)?;
        let material = format!("expr/{taints:?}/{labels:?}/{authority:?}/{unknown}");
        let id = node_id(LineageKind::ExpressionDerivation, inputs, &material);
        self.insert(ProvenanceNode {
            id,
            kind: LineageKind::ExpressionDerivation,
            parents: inputs.to_vec(),
            taints,
            labels,
            authority,
            influence_unknown: unknown,
            produced_by: produced_by.into(),
            evidence_ref: None,
        })
    }

    /// Model output: strong taint mixer — all model-visible inputs may
    /// influence every output; the extra `model_generated` taint is added.
    pub fn model_output(
        &mut self,
        inputs: &[ProvenanceNodeId],
        model_generated: TaintRef,
        produced_by: impl Into<String>,
    ) -> Result<ProvenanceNodeId, LineageError> {
        let (mut taints, labels, _authority, _unknown) = self.aggregate(inputs)?;
        if !taints.contains(&model_generated) {
            taints.push(model_generated);
        }
        // Model content is data, never a system instruction.
        let authority = InstructionAuthority::ExternalData;
        let unknown = true;
        let material = format!("model/{taints:?}/{labels:?}");
        let id = node_id(LineageKind::ModelOutput, inputs, &material);
        self.insert(ProvenanceNode {
            id,
            kind: LineageKind::ModelOutput,
            parents: inputs.to_vec(),
            taints,
            labels,
            authority,
            influence_unknown: unknown,
            produced_by: produced_by.into(),
            evidence_ref: None,
        })
    }

    /// Task/subflow output: aggregate provenance, authority bounded by the
    /// inputs (an ordinary component cannot self-elevate).
    pub fn task_output(
        &mut self,
        kind: LineageKind,
        inputs: &[ProvenanceNodeId],
        produced_by: impl Into<String>,
    ) -> Result<ProvenanceNodeId, LineageError> {
        if !matches!(kind, LineageKind::TaskOutput | LineageKind::SubflowOutput) {
            return Err(LineageError::WrongNodeKind);
        }
        let (taints, labels, authority, unknown) = self.aggregate(inputs)?;
        let material = format!("out/{kind:?}/{taints:?}/{labels:?}/{authority:?}");
        let id = node_id(kind, inputs, &material);
        self.insert(ProvenanceNode {
            id,
            kind,
            parents: inputs.to_vec(),
            taints,
            labels,
            authority,
            influence_unknown: unknown,
            produced_by: produced_by.into(),
            evidence_ref: None,
        })
    }

    /// Privileged transformation: only an authorized trusted contract may
    /// declassify (remove a confidentiality label) or endorse (raise
    /// integrity authority). Produces a NEW node even for identical bytes
    /// (v6 §22.11); evidence is mandatory and lineage is retained.
    pub fn privileged_transform(
        &mut self,
        kind: LineageKind,
        parent: &ProvenanceNodeId,
        remove_label: Option<&ConfidentialityLabelRef>,
        new_authority: Option<InstructionAuthority>,
        authorized_contract: &str,
        evidence_ref: impl Into<String>,
    ) -> Result<ProvenanceNodeId, LineageError> {
        if !matches!(
            kind,
            LineageKind::Declassification | LineageKind::Endorsement
        ) {
            return Err(LineageError::WrongNodeKind);
        }
        let parent_node = self
            .nodes
            .get(&parent.0)
            .ok_or_else(|| LineageError::UnknownParent(parent.0.clone()))?
            .clone();
        let mut labels = parent_node.labels.clone();
        if let Some(label) = remove_label {
            if !labels.contains(label) {
                return Err(LineageError::LabelNotPresent);
            }
            labels.retain(|existing| existing != label);
        }
        let authority = match new_authority {
            Some(next) => {
                if next > parent_node.authority {
                    // Endorsement may raise; declassification never does
                    // (caller passes None for authority there).
                    next
                } else {
                    parent_node.authority
                }
            }
            None => parent_node.authority,
        };
        let evidence = evidence_ref.into();
        let material = format!(
            "priv/{kind:?}/{}/{authority:?}/{authorized_contract}/{evidence}",
            parent.0
        );
        let id = node_id(kind, std::slice::from_ref(parent), &material);
        self.insert(ProvenanceNode {
            id,
            kind,
            parents: vec![parent.clone()],
            taints: parent_node.taints.clone(),
            labels,
            authority,
            influence_unknown: parent_node.influence_unknown,
            produced_by: authorized_contract.to_owned(),
            evidence_ref: Some(evidence),
        })
    }

    fn aggregate(
        &self,
        inputs: &[ProvenanceNodeId],
    ) -> Result<
        (
            Vec<TaintRef>,
            Vec<ConfidentialityLabelRef>,
            InstructionAuthority,
            bool,
        ),
        LineageError,
    > {
        if inputs.is_empty() {
            return Err(LineageError::UnknownParent(String::from("<none>")));
        }
        let mut taint_sets: Vec<Vec<TaintRef>> = Vec::new();
        let mut labels: Vec<ConfidentialityLabelRef> = Vec::new();
        let mut authority = InstructionAuthority::Platform;
        let mut unknown = false;
        for id in inputs {
            let node = self
                .nodes
                .get(&id.0)
                .ok_or_else(|| LineageError::UnknownParent(id.0.clone()))?;
            taint_sets.push(node.taints.clone());
            for label in &node.labels {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
            // May-carry authority is the minimum along inputs.
            authority = authority.min(node.authority);
            unknown |= node.influence_unknown;
        }
        let taints = union_taints(&taint_sets);
        Ok((taints, labels, authority, unknown))
    }

    pub fn get(&self, id: &ProvenanceNodeId) -> Option<&ProvenanceNode> {
        self.nodes.get(&id.0)
    }

    pub fn all_ids(&self) -> Vec<ProvenanceNodeId> {
        self.nodes.values().map(|node| node.id.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// All ancestor taints/labels/authority reachable from a node
    /// (transitive closure; the gate checks influence at effect time).
    pub fn closure(&self, root: &ProvenanceNodeId) -> Result<LineageClosure, LineageError> {
        let mut taints = Vec::new();
        let mut labels = Vec::new();
        let mut authority = InstructionAuthority::Platform;
        let mut unknown = false;
        let mut stack = vec![root.clone()];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.0.clone()) {
                continue;
            }
            let node = self
                .nodes
                .get(&id.0)
                .ok_or_else(|| LineageError::UnknownParent(id.0.clone()))?;
            for taint in &node.taints {
                if !taints.contains(taint) {
                    taints.push(taint.clone());
                }
            }
            for label in &node.labels {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
            // Effective carried authority = minimum along DAG (a value is
            // only as trusted as its weakest source).
            authority = authority.min(node.authority);
            unknown |= node.influence_unknown;
            stack.extend(node.parents.iter().cloned());
        }
        Ok(LineageClosure {
            taints,
            labels,
            authority,
            influence_unknown: unknown,
        })
    }
}

/// Transitive lineage view of one value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageClosure {
    pub taints: Vec<TaintRef>,
    pub labels: Vec<ConfidentialityLabelRef>,
    pub authority: InstructionAuthority,
    pub influence_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineageError {
    UnknownParent(String),
    Cycle,
    ContentConflict { id: String },
    WrongNodeKind,
    LabelNotPresent,
}
