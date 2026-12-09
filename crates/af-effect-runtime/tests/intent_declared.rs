//! SPEC P8 §4/§17.B: Exact EffectIntent, declared envelope, parameter
//! TOCTOU, occurrence bounds, guards, Unknown ≠ Pure.

mod common;

use af_effect::{EffectAtom, EffectEntry, EffectRow, EffectSignature};
use af_effect_runtime::*;
use af_semantic::PrimitiveConstant;
use common::*;
use std::collections::BTreeMap;

fn port_inputs() -> BTreeMap<u32, PrimitiveConstant> {
    BTreeMap::from([(1u32, PrimitiveConstant::Bool(true))])
}

#[test]
fn declared_envelope_covers_exact_atom() {
    let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 3)]);
    let intent = intent(IntentSpec::default());
    let occurrences = OccurrenceLedger::default();
    let atom = declared
        .check(&intent, &BTreeMap::new(), &occurrences)
        .expect("read is declared");
    assert_eq!(atom.operation.name, OP_READ);
    assert_eq!(occurrences.observed(&atom), 0);
}

#[test]
fn unknown_row_is_not_pure_and_grants_nothing() {
    let declared = DeclaredEnvelope::new(EffectSignature {
        row: EffectRow::Unknown,
    });
    assert!(!declared.is_pure());
    let intent = intent(IntentSpec::default());
    let denial = declared
        .check(&intent, &BTreeMap::new(), &OccurrenceLedger::default())
        .expect_err("unknown row cannot grant");
    assert!(
        matches!(denial, DeclarationDenial::OutsideEnvelope { .. }),
        "{denial:?}"
    );
}

#[test]
fn pure_envelope_refuses_every_effect() {
    let declared = DeclaredEnvelope::pure();
    let intent = intent(IntentSpec::default());
    let denial = declared
        .check(&intent, &BTreeMap::new(), &OccurrenceLedger::default())
        .unwrap_err();
    assert!(matches!(denial, DeclarationDenial::OutsideEnvelope { .. }));
}

#[test]
fn mechanism_capability_is_not_semantic_effect() {
    // network.egress declared, database.read requested — distinct operations.
    let declared = declared_closed(vec![EffectEntry {
        atom: EffectAtom {
            operation: af_effect::EffectOperationRef {
                catalog: "mechanism.test/v1".to_owned(),
                name: "network.egress".to_owned(),
            },
            resource_selector: selector(1, "customer"),
            qualifiers: Vec::new(),
        },
        bounds: af_effect::OccurrenceBounds::finite(0, 10).unwrap(),
        guard: af_effect::EffectGuard::Unconditional,
    }]);
    let intent = intent(IntentSpec::default());
    let denial = declared
        .check(&intent, &BTreeMap::new(), &OccurrenceLedger::default())
        .unwrap_err();
    assert!(matches!(denial, DeclarationDenial::OutsideEnvelope { .. }));
}

#[test]
fn same_operation_wrong_resource_scope_refused() {
    let declared = declared_closed(vec![entry(OP_READ, 1, "audit", 5)]);
    let intent = intent(IntentSpec::default()); // table=customer
    let denial = declared
        .check(&intent, &BTreeMap::new(), &OccurrenceLedger::default())
        .unwrap_err();
    assert!(matches!(denial, DeclarationDenial::OutsideEnvelope { .. }));
}

#[test]
fn occurrence_upper_bound_enforced() {
    let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 2)]);
    let intent = intent(IntentSpec::default());
    let atom = DeclaredEnvelope::atom_of(&intent);
    let mut occurrences = OccurrenceLedger::default();
    occurrences.record(&atom);
    occurrences.record(&atom);
    let denial = declared
        .check(&intent, &BTreeMap::new(), &occurrences)
        .unwrap_err();
    assert!(matches!(
        denial,
        DeclarationDenial::OccurrenceBoundExceeded { bound: 2, .. }
    ));
}

#[test]
fn guard_input_equality_must_hold() {
    let declared = declared_closed(vec![guarded_entry(OP_READ, 1, "customer", 1)]);
    let intent = intent(IntentSpec::default());
    // Guard on port 1: false input refuses.
    let mut denied_inputs = BTreeMap::new();
    denied_inputs.insert(1u32, PrimitiveConstant::Bool(false));
    let denial = declared
        .check(&intent, &denied_inputs, &OccurrenceLedger::default())
        .unwrap_err();
    assert!(matches!(
        denial,
        DeclarationDenial::GuardUnsatisfied { port_no: 1 }
    ));
    // True input passes.
    declared
        .check(&intent, &port_inputs(), &OccurrenceLedger::default())
        .expect("guard satisfied");
}

#[test]
fn exact_intent_digest_changes_with_arguments() {
    let a = intent(IntentSpec {
        arguments: vec![("id".to_owned(), PrimitiveConstant::String("c1".to_owned()))],
        ..IntentSpec::default()
    });
    let b = intent(IntentSpec {
        arguments: vec![("id".to_owned(), PrimitiveConstant::String("c2".to_owned()))],
        ..IntentSpec::default()
    });
    assert_ne!(a.digest_hex(), b.digest_hex());
    assert!(a.grant_still_covers(&a.digest_hex(), 1));
    assert!(
        !a.grant_still_covers(&b.digest_hex(), 1),
        "parameter TOCTOU"
    );
}

#[test]
fn grant_invalidated_by_resource_rebind_and_generation_change() {
    let original = intent(IntentSpec::default());
    let rebound = intent(IntentSpec {
        table: "audit".to_owned(),
        ..IntentSpec::default()
    });
    assert_ne!(original.digest_hex(), rebound.digest_hex());
    assert!(
        !original.grant_still_covers(&original.digest_hex(), 2),
        "generation change"
    );
    assert!(
        !original.grant_still_covers(&rebound.digest_hex(), 1),
        "resource rebind"
    );
}

#[test]
fn digest_is_deterministic_for_identical_intents() {
    let a = intent(IntentSpec::default());
    let b = intent(IntentSpec::default());
    assert_eq!(a.digest_hex(), b.digest_hex());
    assert_eq!(a, b);
}
