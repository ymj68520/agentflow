//! The Declared-effects facet (v6 §3.4/§13.10): the frozen component
//! `EffectSignature` is the upper bound. Runtime grants prove
//! `Requested ⊆ Declared` with the frozen containment algebra and count
//! logical occurrences against declared bounds; unknown rows never grant.

use crate::intent::ExactEffectIntent;
use af_effect::{
    EffectAtom, EffectEntry, EffectGuard, EffectIdempotencyQualifier, EffectOperationRef,
    EffectRow, EffectSignature, OccurrenceBounds, OccurrenceCeiling, ResourceSelector,
    ScopeBinding, algebra,
};
use std::collections::BTreeMap;

/// Why an intent is outside the declared envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclarationDenial {
    /// The exact atom is not covered by any declared entry
    /// (`Unproven` from the frozen algebra, including unknown/⊤ rows).
    OutsideEnvelope { reason: String },
    /// A declared conditional guard is not satisfied by the exact inputs.
    GuardUnsatisfied { port_no: u32 },
    /// The declared occurrence upper bound is exhausted.
    OccurrenceBoundExceeded { operation: String, bound: u64 },
}

/// Counts logical effect occurrences per declared atom identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OccurrenceLedger {
    counts: BTreeMap<String, u64>,
}

impl OccurrenceLedger {
    fn atom_key(atom: &EffectAtom) -> String {
        let mut scopes: Vec<&ScopeBinding> = atom.resource_selector.scope_bindings.iter().collect();
        scopes.sort_by(|a, b| a.key.cmp(&b.key));
        let qualifiers: Vec<(u32, u32)> = atom
            .qualifiers
            .iter()
            .map(|qualifier| (qualifier.family_no(), qualifier.member_no()))
            .collect();
        format!(
            "{}/{}:port{}:{:?}:q{qualifiers:?}",
            atom.operation.catalog,
            atom.operation.name,
            atom.resource_selector.requirement_port_no,
            scopes
                .iter()
                .map(|scope| (&scope.key, &scope.value))
                .collect::<Vec<_>>()
        )
    }

    pub fn observed(&self, atom: &EffectAtom) -> u64 {
        self.counts.get(&Self::atom_key(atom)).copied().unwrap_or(0)
    }

    /// Records one actual occurrence (only after an APPLIED receipt exists;
    /// callers drive this from the receipt ledger).
    pub fn record(&mut self, atom: &EffectAtom) {
        *self.counts.entry(Self::atom_key(atom)).or_insert(0) += 1;
    }
}

/// One component's declared effect envelope (frozen `EffectSignature`).
#[derive(Debug, Clone)]
pub struct DeclaredEnvelope {
    signature: EffectSignature,
}

impl DeclaredEnvelope {
    #[must_use]
    pub fn new(signature: EffectSignature) -> Self {
        Self { signature }
    }

    /// The pure envelope (∅): nothing may be granted.
    #[must_use]
    pub fn pure() -> Self {
        Self::new(EffectSignature {
            row: EffectRow::Closed(Vec::new()),
        })
    }

    /// Builds the exact atom this intent requests.
    #[must_use]
    pub fn atom_of(intent: &ExactEffectIntent) -> EffectAtom {
        let qualifiers = match intent.idempotency {
            EffectIdempotencyQualifier::Natural => {
                vec![af_effect::EffectQualifier::Idempotency(
                    EffectIdempotencyQualifier::Natural,
                )]
            }
            EffectIdempotencyQualifier::None => Vec::new(),
        };
        EffectAtom {
            operation: intent.operation.clone(),
            resource_selector: ResourceSelector {
                requirement_port_no: intent.resource.requirement_port_no,
                scope_bindings: intent.scope_bindings(),
            },
            qualifiers,
        }
    }

    fn entries(&self) -> Option<&[EffectEntry]> {
        match &self.signature.row {
            EffectRow::Closed(entries) => Some(entries),
            // Open rows are not granted from in this internal model: their
            // residual requires a bounded-open runtime row that no frozen
            // machine rule defines; fail closed.
            EffectRow::Open(_) | EffectRow::Unknown => None,
        }
    }

    /// Evaluates a declared guard against exact component port inputs.
    fn guard_satisfied(
        guard: &EffectGuard,
        port_inputs: &BTreeMap<u32, af_semantic::PrimitiveConstant>,
    ) -> bool {
        match guard {
            EffectGuard::Unconditional => true,
            EffectGuard::InputEquals(equals) => port_inputs
                .get(&equals.port_no)
                .is_some_and(|value| value == &equals.expected),
        }
    }

    /// The declared facet: exact atom covered, guard satisfied, occurrence
    /// bound not exhausted.
    pub fn check(
        &self,
        intent: &ExactEffectIntent,
        port_inputs: &BTreeMap<u32, af_semantic::PrimitiveConstant>,
        occurrences: &OccurrenceLedger,
    ) -> Result<EffectAtom, DeclarationDenial> {
        let atom = Self::atom_of(intent);
        let entries = self
            .entries()
            .ok_or_else(|| DeclarationDenial::OutsideEnvelope {
                reason: "open/unknown effect row is not a grant in the internal model".to_owned(),
            })?;
        // Find the matching declared entry and evaluate its bound/guard.
        let mut matching: Option<&EffectEntry> = None;
        for entry in entries {
            if entry.atom.operation == atom.operation
                && entry.atom.resource_selector == atom.resource_selector
                && entry.atom.qualifiers == atom.qualifiers
            {
                matching = Some(entry);
                break;
            }
        }
        let entry = matching.ok_or_else(|| {
            // Cross-check with the frozen algebra for a machine reason.
            let singleton = EffectSignature {
                row: EffectRow::Closed(vec![EffectEntry {
                    atom: atom.clone(),
                    bounds: OccurrenceBounds::finite(1, 1).expect("1..=1 valid"),
                    guard: EffectGuard::Unconditional,
                }]),
            };
            let reason = match algebra::contains(&singleton, &self.signature) {
                algebra::Proof::Proven => "entry match bug".to_owned(),
                algebra::Proof::Unproven(why) => format!("{why:?}"),
            };
            DeclarationDenial::OutsideEnvelope { reason }
        })?;
        if !Self::guard_satisfied(&entry.guard, port_inputs) {
            let port_no = match &entry.guard {
                EffectGuard::InputEquals(equals) => equals.port_no,
                EffectGuard::Unconditional => 0,
            };
            return Err(DeclarationDenial::GuardUnsatisfied { port_no });
        }
        if let OccurrenceCeiling::Finite(upper) = entry.bounds.upper {
            if occurrences.observed(&atom) >= upper {
                return Err(DeclarationDenial::OccurrenceBoundExceeded {
                    operation: format!("{}/{}", atom.operation.catalog, atom.operation.name),
                    bound: upper,
                });
            }
        }
        Ok(atom)
    }

    /// `true` when the envelope is pure (∅).
    #[must_use]
    pub fn is_pure(&self) -> bool {
        matches!(&self.signature.row, EffectRow::Closed(entries) if entries.is_empty())
    }

    /// The declared operation set (inspection for reports/tests).
    pub fn declared_operations(&self) -> Vec<&EffectOperationRef> {
        self.entries()
            .unwrap_or(&[])
            .iter()
            .map(|entry| &entry.atom.operation)
            .collect()
    }
}
