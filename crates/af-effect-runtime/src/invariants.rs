//! Cross-ledger enforcement invariants (v6 §21 #6/#7; SPEC P8 §K):
//! `Actual ⊆ Granted ⊆ Declared`, grant single-use, receipts separate from
//! task outcomes. The grant gate proves these per decision; this module
//! re-derives them from ledgers after the fact (audit-style check).

use crate::declared::{DeclaredEnvelope, OccurrenceLedger};
use crate::grant::EffectGrant;
use crate::intent::ExactEffectIntent;
use crate::receipt::{EffectReceipt, ObservedReality};
use af_reference_interpreter::EffectReceiptState;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnforcementViolation {
    ActualWithoutGrant { intent_digest: String },
    GrantOutsideDeclared { intent_digest: String },
    GrantReused { grant_id: String, times: usize },
    UnknownWithoutReconciliation { intent_digest: String },
}

/// Everything the post-hoc checker needs from one enforced execution.
pub struct EnforcementSnapshot<'a> {
    pub declared: &'a DeclaredEnvelope,
    pub occurrences: &'a OccurrenceLedger,
    pub grants: &'a [EffectGrant],
    pub intents: &'a [ExactEffectIntent],
    pub receipts: &'a [EffectReceipt],
    pub reconciled_not_applied: &'a BTreeSet<String>,
    pub port_inputs: &'a BTreeMap<u32, af_semantic::PrimitiveConstant>,
}

/// Re-derives Actual ⊆ Granted ⊆ Declared from the ledgers.
pub fn check_inclusion(
    snapshot: &EnforcementSnapshot<'_>,
) -> Result<(), Vec<EnforcementViolation>> {
    let mut violations = Vec::new();
    let by_digest: BTreeMap<String, &ExactEffectIntent> = snapshot
        .intents
        .iter()
        .map(|intent| (intent.digest_hex(), intent))
        .collect();

    // Granted ⊆ Declared + single-use accounting.
    let mut granted_digests: BTreeSet<String> = BTreeSet::new();
    for grant in snapshot.grants {
        if snapshot
            .declared
            .check(
                by_digest
                    .get(&grant.intent_digest)
                    .copied()
                    .expect("grant references a known intent"),
                snapshot.port_inputs,
                snapshot.occurrences,
            )
            .is_err()
        {
            violations.push(EnforcementViolation::GrantOutsideDeclared {
                intent_digest: grant.intent_digest.clone(),
            });
        }
        granted_digests.insert(grant.intent_digest.clone());
    }
    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
    for grant in snapshot.grants {
        if grant.is_used() {
            *uses.entry(grant.intent_digest.clone()).or_insert(0) += 1;
        }
    }
    for (digest, times) in uses {
        if times > 1 {
            violations.push(EnforcementViolation::GrantReused {
                grant_id: digest.clone(),
                times,
            });
        }
    }

    // Actual (APPLIED/PARTIAL receipts) ⊆ Granted.
    for receipt in snapshot.receipts {
        if matches!(
            receipt.state,
            EffectReceiptState::Applied | EffectReceiptState::PartiallyApplied
        ) && !granted_digests.contains(&receipt.intent_digest)
        {
            violations.push(EnforcementViolation::ActualWithoutGrant {
                intent_digest: receipt.intent_digest.clone(),
            });
        }
        if receipt.state == EffectReceiptState::StillUnknown
            && !snapshot
                .reconciled_not_applied
                .contains(&receipt.intent_digest)
        {
            violations.push(EnforcementViolation::UnknownWithoutReconciliation {
                intent_digest: receipt.intent_digest.clone(),
            });
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// Map a receipt state to the four-value external reality.
#[must_use]
pub fn reality_of(receipt: &EffectReceipt) -> ObservedReality {
    ObservedReality::from_receipt(receipt.state)
}
