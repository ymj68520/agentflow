//! Compensation (v6 §3.6, §22.10, §24.21; SPEC P8 §14): a
//! `purpose = COMPENSATION` EffectIntent with its own grant path, never a
//! hidden rollback method. Only confirmed-APPLIED effects are compensated,
//! in reverse canonical receipt order; UNKNOWN/PARTIAL must be reconciled
//! first. The forward ledger and forward outcome are never modified, and
//! compensation does not refund forward budget.

use crate::intent::{Purpose, RecoveryContract};
use crate::receipt::EffectReceipt;

/// One planned compensation step derived from a forward APPLIED receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompensationStep {
    pub forward_intent_digest: String,
    pub forward_dispatch_id: String,
    pub compensating_operation: af_effect::EffectOperationRef,
    pub resource: crate::intent::LogicalResourceIdentity,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompensationDenial {
    UnknownOrPartialFirst { intent_digest: String },
    NoCompensationContract { intent_digest: String },
    Empty,
}

/// Derives the reverse-canonical-order compensation plan.
///
/// - `applied`: APPLIED forward receipts, already in canonical order.
/// - `contracts`: per-intent compensating operation mapping (a component
///   without one cannot be compensated).
/// - `unresolved`: intent digests still UNKNOWN/PARTIAL — they block.
pub fn plan(
    applied: &[EffectReceipt],
    contracts: &std::collections::BTreeMap<
        String,
        (
            af_effect::EffectOperationRef,
            crate::intent::LogicalResourceIdentity,
        ),
    >,
    unresolved: &[String],
) -> Result<Vec<CompensationStep>, CompensationDenial> {
    for receipt in applied {
        if unresolved.contains(&receipt.intent_digest) {
            return Err(CompensationDenial::UnknownOrPartialFirst {
                intent_digest: receipt.intent_digest.clone(),
            });
        }
    }
    if applied.is_empty() {
        return Err(CompensationDenial::Empty);
    }
    let mut steps = Vec::new();
    for receipt in applied.iter().rev() {
        let Some((operation, resource)) = contracts.get(&receipt.intent_digest) else {
            return Err(CompensationDenial::NoCompensationContract {
                intent_digest: receipt.intent_digest.clone(),
            });
        };
        steps.push(CompensationStep {
            forward_intent_digest: receipt.intent_digest.clone(),
            forward_dispatch_id: receipt.dispatch_id.clone(),
            compensating_operation: operation.clone(),
            resource: resource.clone(),
            idempotency_key: format!("compensate/{}", receipt.dispatch_id),
        });
    }
    Ok(steps)
}

/// Marker helper: compensation intents always carry purpose, recovery
/// class and a stable idempotency key derived from the forward dispatch.
#[must_use]
pub fn purpose() -> Purpose {
    Purpose::Compensation
}

#[must_use]
pub fn recovery_contract() -> RecoveryContract {
    RecoveryContract::Compensatable
}
