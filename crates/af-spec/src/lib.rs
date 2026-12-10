//! `af-spec` — the AgentFlow specification registry layer.
//!
//! Phase 2B foundation: the stable symbol system of the AgentFlow
//! specification itself. Every long-term ABI — schema, protocol, opcode,
//! event, command, profile, rule, field number, variant number, enum value
//! number — is registered here instead of being named ad hoc in code or
//! Markdown.
//!
//! What lives here:
//!
//! - [`model`] — typed models of the registry JSON instances
//!   (`agentflow.spec.registry@1` in `spec/idl/specification-registry.afidl`
//!   is the normative shape authority);
//! - [`tables`] — the rule-area closed table and implementation-drift checks
//!   for the pre-existing closed tables (hash domains, AFIDL primitives);
//! - [`opcodes`] — the 13 kernel opcode normative-sheet validation (P2):
//!   ABI drift, sheet structure, closed decision/command/event sets and
//!   conformance registry coverage;
//! - [`abi`] — extraction of numbered schema members and the
//!   `check_current_schema_against_abi_registry` consistency check
//!   (number-never-reused enforcement);
//! - [`check`] — the cross-reference validator driving `spec-check`;
//! - [`runtime_contracts`] — P10 runtime machine contract closure register
//!   (M1–M5 inventory, closed vocabularies, invariant chains, conflicts,
//!   oracle gaps and E2E coverage classification);
//! - [`runtime_validation`] — the P10 contract validator (25 typed checks,
//!   fail-closed registry guards and on-disk evidence surface);
//! - [`runtime_readiness`] — the P10 release-readiness evaluator and the
//!   deterministic JSON projection of the closure register;
//! - [`runtime_drafts`] — P11 unregistered Plan/Journal machine-contract
//!   drafts (parser, DCV validator, cross-contract checks);
//! - [`runtime_oracle`] — P11 independent conformance oracle preparation
//!   (static/negative/invariant/exact-draft cases, never frozen goldens);
//! - [`runtime_closure`] — P12 field-level normative closure evaluator
//!   (evidence levels, 15 closure conditions, authority matrix);
//! - [`runtime_registration`] — P12 registration prerequisite review
//!   (RRV checks and computed ABI numbering demand);
//! - [`runtime_preflight`] — P13 canonical encoding preflight (C10/C11
//!   sub-issues, participation matrix, experimental ACE1 encoder);
//! - [`runtime_decisions`] — P13 normative decision dossier ND-01..ND-12
//!   and the numbering/golden dependency DAG.
//! - [`runtime_adjudication`] — P14 decision adjudication preflight
//!   (candidate comparison engine, review-state machine, counterexamples,
//!   approval dependency graph, compatibility proofs and approval packets).
//!
//! Layering: `af-core ← af-idl ← af-spec`. This crate is spec tooling; it
//! contains no runtime semantics (no Semantic IR, Plan, Journal, Runtime
//! Command, ...).

pub mod abi;
pub mod anchors;
pub mod check;
pub mod error;
pub mod fs;
pub mod model;
pub mod opcodes;
pub(crate) mod platform;
pub mod runtime_adjudication;
pub mod runtime_approval_evidence;
pub mod runtime_audit_evidence;
pub mod runtime_audit_hardening;
pub mod runtime_audit_proof_binding;
pub mod runtime_authority_boundary_evaluation;
pub mod runtime_authority_enforcement_transaction;
pub mod runtime_authority_freshness_repair_transaction;
pub mod runtime_bootstrap_read_consistency;
pub mod runtime_capability_domain_consumption;
pub mod runtime_cleanup_provenance;
pub mod runtime_closure;
pub mod runtime_commitment_permit_closure;
pub mod runtime_contract_alignment;
pub mod runtime_contract_preflight;
pub mod runtime_contracts;
pub mod runtime_cross_uid_isolation_evaluation;
pub mod runtime_decisions;
pub mod runtime_drafts;
pub mod runtime_durable_history_retention;
pub mod runtime_durable_transaction_identity;
pub mod runtime_evidence_epoch_publication;
pub mod runtime_execution_security_closure;
pub mod runtime_genesis_authority_continuity;
pub mod runtime_global_store_authority;
pub mod runtime_kernel_local_writer;
pub mod runtime_legacy_state_ownership;
pub mod runtime_local_crash_recovery;
pub mod runtime_local_durable_prototype;
pub mod runtime_lockgraph_entry_audit;
pub mod runtime_mandatory_security_gate;
pub mod runtime_mutation_linearization_evidence;
pub mod runtime_oracle;
mod runtime_p21_support;
pub mod runtime_p43_support;
pub mod runtime_preflight;
pub mod runtime_protected_append_binding_closure;
pub mod runtime_reader_reclamation_coordination;
pub mod runtime_readiness;
pub mod runtime_registration;
pub mod runtime_release_bootstrap_entry_closure;
pub mod runtime_release_mutation_surface;
pub mod runtime_release_transaction_authority;
pub mod runtime_schema_closure;
pub mod runtime_store_authority_preflight;
pub mod runtime_store_genesis_admission;
pub mod runtime_transaction_integrity_recovery;
pub mod runtime_trusted_boundary_transaction;
pub mod runtime_validation;
pub mod runtime_version_replay;
pub mod runtime_version_scope;
pub mod runtime_version_wire_binding;
pub mod tables;

pub use check::{Layout, Report, SpecCheck};
pub use error::SpecError;
pub use opcodes::{
    INTERNAL_DECISIONS, JOURNAL_EVENT_FAMILY, RUNTIME_COMMANDS, SHEET_SECTIONS, check_all,
};
