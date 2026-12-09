//! The content-addressed static LockGraph (SPEC task §5.2, v6 §24.2).
//!
//! v6 §24.2 freezes the resolver shape: "`ResolutionSnapshot` 与
//! `LockGraph` 都是 content-addressed; fresh resolution 与 locked rebuild
//! 分开, locked rebuild 不允许静默 substitution; semantic dependency graph
//! v1 要求 acyclic." The full `agentflow.resolver-semantics@1` package
//! machinery (per-edge eligible-version selection, yank/revoked
//! eligibility) has no materialized machine definition in this repository,
//! so this module implements exactly the part that is frozen *and*
//! machine-defined here: the **subflow dependency closure** of the existing
//! resolution snapshot, content-addressed under the already-registered
//! `lock-graph` digest domain.
//!
//! What is deliberately NOT here: package-version eligibility, yank/revoke
//! handling, multi-version coexistence and any registry I/O. Those stay
//! `NOT_IMPLEMENTED` in the coverage matrix until their machine definitions
//! are materialized (SPEC task §5.2: only frozen parts are implemented).
//!
//! The graph is an in-memory static object. Its digest is computed over a
//! deterministic, domain-separated composition of the exact dependency
//! edges — the same edges the resolver snapshot identity exposes — so that
//! two snapshots with identical closures produce identical digests and any
//! substitution is detectable by digest comparison.

use crate::diagnostic::code;
use af_computation::StaticComputationResolutionSnapshot;
use af_core::{DigestDomain, DigestRef};
use af_semantic::DigestRefValue;

/// Why the static LockGraph could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockGraphFailure {
    /// A target pin has no recorded dependency list — fail closed rather
    /// than guessing the closure.
    MissingDependencies(DigestRefValue),
    /// A dependency edge points at a digest that is not itself a resolved
    /// target: the closure is not closed.
    NotClosed { missing: DigestRefValue },
    /// The dependency graph contains a cycle; v1 requires acyclicity.
    Cycle { path: Vec<String> },
}

impl LockGraphFailure {
    /// The stable diagnostic code for this failure.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingDependencies(_) | Self::NotClosed { .. } | Self::Cycle { .. } => {
                code::LOCK_GRAPH_FAILED
            }
        }
    }
}

/// Sort/identity key for a digest value — the same byte-wise key the
/// resolver snapshot identity uses.
fn digest_key(value: &DigestRefValue) -> (&str, &str, &str) {
    (&value.algorithm, &value.domain, &value.hex)
}

/// One dependency edge: a resolved subflow target and its exact direct
/// dependencies, sorted by digest key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockGraphEdge {
    pub target: DigestRefValue,
    pub dependencies: Vec<DigestRefValue>,
}

/// The content-addressed static LockGraph over the subflow dependency
/// closure of one immutable resolution snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockGraph {
    edges: Vec<LockGraphEdge>,
    digest: DigestRef,
}

impl LockGraph {
    /// Builds the graph from the snapshot's resolver identity — the exact
    /// target/dependency associations the resolver resolved. Fails closed on
    /// missing dependency lists, unclosed closures and cycles.
    ///
    /// # Errors
    /// [`LockGraphFailure`] when the closure is not closed, not acyclic or
    /// has incomplete records.
    pub fn build(
        snapshot: &StaticComputationResolutionSnapshot<'_, '_, '_>,
    ) -> Result<Self, LockGraphFailure> {
        let identity = snapshot.resolver_identity();
        let mut edges = Vec::new();
        for target in identity.subflow_targets() {
            let Some(dependencies) = target.direct_dependencies() else {
                return Err(LockGraphFailure::MissingDependencies(
                    target.semantic_ir_digest().clone(),
                ));
            };
            let mut dependencies = dependencies.to_vec();
            dependencies.sort_by(|left, right| digest_key(left).cmp(&digest_key(right)));
            edges.push(LockGraphEdge {
                target: target.semantic_ir_digest().clone(),
                dependencies,
            });
        }
        edges.sort_by(|left, right| digest_key(&left.target).cmp(&digest_key(&right.target)));

        // Closure: every dependency edge must land on a resolved target.
        let sources: std::collections::HashSet<(&str, &str, &str)> =
            edges.iter().map(|edge| digest_key(&edge.target)).collect();
        for edge in &edges {
            for dependency in &edge.dependencies {
                if !sources.contains(&digest_key(dependency)) {
                    return Err(LockGraphFailure::NotClosed {
                        missing: dependency.clone(),
                    });
                }
            }
        }

        // Acyclicity: DFS with an explicit visiting set over digest keys.
        let adjacency: std::collections::HashMap<(&str, &str, &str), &[DigestRefValue]> = edges
            .iter()
            .map(|edge| (digest_key(&edge.target), edge.dependencies.as_slice()))
            .collect();
        let mut visiting: Vec<(&str, &str, &str)> = Vec::new();
        let mut visited: std::collections::HashSet<(&str, &str, &str)> =
            std::collections::HashSet::new();
        for edge in &edges {
            let root = digest_key(&edge.target);
            visit(root, &adjacency, &mut visiting, &mut visited)?;
        }

        let digest = Self::content_address(&edges);
        Ok(Self { edges, digest })
    }

    /// The `lock-graph` domain digest of the exact edge set.
    #[must_use]
    pub fn digest(&self) -> &DigestRef {
        &self.digest
    }

    /// The edges, sorted by target digest key.
    #[must_use]
    pub fn edges(&self) -> &[LockGraphEdge] {
        &self.edges
    }

    /// The deterministic, domain-separated byte composition of the edge
    /// set. Implementation-defined DRAFT layout (no frozen PlanCore/LockGraph
    /// wire IDL exists): `af-compiler/lock-graph-payload@1` edition tag, then
    /// `algorithm \0 domain \0 hex \0` per edge target followed by its
    /// dependency count and dependencies in the same form. Only frozen
    /// content (digest pins) enters the payload.
    fn content_address(edges: &[LockGraphEdge]) -> DigestRef {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"af-compiler/lock-graph-payload@1\x00");
        payload.extend_from_slice(&u64::to_be_bytes(edges.len() as u64));
        for edge in edges {
            push_digest(&mut payload, &edge.target);
            payload.extend_from_slice(&u64::to_be_bytes(edge.dependencies.len() as u64));
            for dependency in &edge.dependencies {
                push_digest(&mut payload, dependency);
            }
        }
        DigestRef::compute(DigestDomain::LockGraph, &payload)
    }
}

fn push_digest(payload: &mut Vec<u8>, value: &DigestRefValue) {
    payload.extend_from_slice(value.algorithm.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.domain.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.hex.as_bytes());
    payload.push(0);
}

fn visit<'a>(
    node: (&'a str, &'a str, &'a str),
    adjacency: &std::collections::HashMap<(&'a str, &'a str, &'a str), &'a [DigestRefValue]>,
    visiting: &mut Vec<(&'a str, &'a str, &'a str)>,
    visited: &mut std::collections::HashSet<(&'a str, &'a str, &'a str)>,
) -> Result<(), LockGraphFailure> {
    if visited.contains(&node) {
        return Ok(());
    }
    if let Some(position) = visiting.iter().position(|entry| *entry == node) {
        let mut path = visiting.split_off(position);
        path.push(node);
        return Err(LockGraphFailure::Cycle {
            path: path.into_iter().map(|(_, _, hex)| hex.to_owned()).collect(),
        });
    }
    visiting.push(node);
    if let Some(dependencies) = adjacency.get(&node) {
        for dependency in *dependencies {
            visit(digest_key(dependency), adjacency, visiting, visited)?;
        }
    }
    visiting.pop();
    visited.insert(node);
    Ok(())
}
