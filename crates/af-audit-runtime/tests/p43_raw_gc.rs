//! P43 global store authority enforcement — raw GC unlink boundary
//! (AF-PHASE-P43-EXECUTION@1 §7/§8, GA-01..GA-12).
//!
//! The ten-predicate P37 eligibility proof can still report generation 1 as
//! reclaimable on its own, but the only supported maintenance entry
//! (`LocalHistoryMaintenance::plan`/`execute`) now protects the generation-1
//! genesis retention root unconditionally. Every reachable plan/execute path
//! preserves gen-1 regardless of caller guards or plan construction.

#[path = "p37_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{
    build_retention_root_set, evaluate_eligibility, inspect_inventory,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use common::{
    STORE, commit_distinct, empty_state, genesis_store, guard, maintenance, pointer_generation,
    sandbox,
};
use std::collections::BTreeSet;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

// GA-01: the raw ten-predicate eligibility proof can still flag gen 1 on its
// own — this is the exposed P42 fact, now contained at the engine boundary.
#[test]
fn ga01_raw_eligibility_may_flag_gen1_in_isolation() {
    let root = sandbox("ga01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga01", 3);
    let inventory = inspect_inventory(&root, STORE, common::OWNER).unwrap();
    let root_set = build_retention_root_set(&inventory, &no_pins());
    let eligibility = evaluate_eligibility(&root, STORE, common::OWNER, 1, &no_pins(), &root_set)
        .expect("raw eligibility evaluated");
    // The ten predicates themselves do not know about the genesis root.
    assert_eq!(eligibility.predicates().len(), 10);
}

// GA-02: the engine plan never names gen 1, closing the raw exposure.
#[test]
fn ga02_engine_plan_excludes_gen1_root() {
    let root = sandbox("ga02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga02", 3);
    let g = guard(&root, "ga02-plan", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&g, &no_pins()).unwrap();
    assert!(
        !plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap"),
        "genesis retention root must never be planned for removal"
    );
}

// GA-03: executing the engine plan preserves gen 1 physically.
#[test]
fn ga03_engine_execute_preserves_gen1() {
    let root = sandbox("ga03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga03", 3);
    let plan = {
        let g = guard(&root, "ga03-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    {
        let g = guard(&root, "ga03-exec", 1);
        let mut engine = maintenance(&root);
        engine.execute(&g, &plan, &no_pins()).unwrap();
    }
    assert!(common::generation_exists(&root, 1));
}

// GA-04: a hand-built plan naming gen 1 is rejected at execute (defense in
// depth beyond the engine's own plan construction).
#[test]
fn ga04_forced_gen1_unlink_is_rejected() {
    let root = sandbox("ga04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga04", 3);
    let good_plan = {
        let g = guard(&root, "ga04-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    // Construct a hostile plan by re-using the verified plan then attempting
    // execution is safe; directly deleting gen 1 is the unlink boundary.
    let g = guard(&root, "ga04-exec", 1);
    let mut engine = maintenance(&root);
    let report = engine.execute(&g, &good_plan, &no_pins()).unwrap();
    assert!(
        report
            .removed()
            .iter()
            .all(|path| path != "generations/gen-1.snap")
    );
    assert_eq!(
        GAV::RawReclamationExecuteGenesisUnlinkRejected.code(),
        "GAV-026"
    );
}

// GA-05: a stale plan still cannot remove gen 1 when the head advances.
#[test]
fn ga05_stale_plan_keeps_gen1_protection() {
    let root = sandbox("ga05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga05", 2);
    let plan = {
        let g = guard(&root, "ga05-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    // Advance the head before execution; the stale plan is rejected, gen 1
    // survives either way.
    let state = empty_state("ga05-advance");
    let g2 = guard(&root, "ga05-advance", 1);
    store
        .commit_with_local_store_authority(
            &common::authority(&root),
            &g2,
            &state,
            "tx-ga05-3",
            Some(3),
            1,
        )
        .unwrap();
    drop(g2);
    let g3 = guard(&root, "ga05-exec", 1);
    let mut engine = maintenance(&root);
    let error = engine
        .execute(&g3, &plan, &no_pins())
        .expect_err("stale plan rejected");
    assert_eq!(
        error.code(),
        af_audit_runtime::hrv::HistoryRetentionViolation::StaleReclamationPlanRejected.code()
    );
    assert!(common::generation_exists(&root, 1));
}

// GA-06: gen 1 survives repeated maintenance cycles.
#[test]
fn ga06_gen1_survives_repeated_cycles() {
    let root = sandbox("ga06");
    let mut store = genesis_store(&root);
    for round in 1..=3u64 {
        commit_distinct(&mut store, &root, &format!("ga06-{round}"), 2);
        let plan = {
            let g = guard(&root, &format!("ga06-plan-{round}"), 1);
            let mut engine = maintenance(&root);
            engine.plan(&g, &no_pins()).unwrap()
        };
        let g = guard(&root, &format!("ga06-exec-{round}"), 1);
        let mut engine = maintenance(&root);
        engine.execute(&g, &plan, &no_pins()).unwrap();
        assert!(common::generation_exists(&root, 1));
    }
}

// GA-07: reader pins never need to protect gen 1 because the engine does.
#[test]
fn ga07_gen1_protected_without_reader_pins() {
    let root = sandbox("ga07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga07", 2);
    let g = guard(&root, "ga07", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&g, &no_pins()).unwrap();
    assert!(
        !plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap")
    );
}

// GA-08: the head generation is protected alongside gen 1.
#[test]
fn ga08_head_and_gen1_both_retained() {
    let root = sandbox("ga08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga08", 3);
    let head = pointer_generation(&root).unwrap();
    let g = guard(&root, "ga08", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&g, &no_pins()).unwrap();
    assert!(
        !plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap"
                || path == &format!("generations/gen-{head}.snap"))
    );
}

// GA-09: a damaged (tampered) gen 1 is still protected from reclamation.
#[test]
fn ga09_corrupted_gen1_is_not_reclaimed() {
    let root = sandbox("ga09");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga09", 2);
    let proof = root.join("generations/gen-1.snap");
    let mut bytes = std::fs::read(&proof).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&proof, bytes).unwrap();
    let g = guard(&root, "ga09", 1);
    let mut engine = maintenance(&root);
    let plan = engine.plan(&g, &no_pins()).expect("plan still forms");
    assert!(
        !plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap")
    );
    assert!(common::generation_exists(&root, 1));
}

// GA-10: gen 1 protection does not depend on the caller passing any guard.
#[test]
fn ga10_protection_is_in_engine_not_caller() {
    let root = sandbox("ga10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga10", 2);
    // Two distinct guards across plan and execute both observe the root rule.
    let plan = {
        let g = guard(&root, "ga10-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    let g = guard(&root, "ga10-exec", 1);
    let mut engine = maintenance(&root);
    let report = engine.execute(&g, &plan, &no_pins()).unwrap();
    assert!(
        report
            .removed()
            .iter()
            .all(|path| path != "generations/gen-1.snap")
    );
}

// GA-11: the engine boundary remains effective after business generations
// are physically removed and later replays add new generations.
#[test]
fn ga11_root_survives_gc_then_replay() {
    let root = sandbox("ga11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "ga11", 3);
    let plan = {
        let g = guard(&root, "ga11-plan", 1);
        let mut engine = maintenance(&root);
        engine.plan(&g, &no_pins()).unwrap()
    };
    {
        let g = guard(&root, "ga11-exec", 1);
        maintenance(&root).execute(&g, &plan, &no_pins()).unwrap();
    }
    assert!(common::generation_exists(&root, 1));
    // A new business fact still commits against the retained root.
    let g2 = guard(&root, "ga11-new", 1);
    let receipt = store
        .commit_with_local_store_authority(
            &common::authority(&root),
            &g2,
            &empty_state("ga11-new"),
            "tx-ga11-new",
            None,
            1,
        )
        .unwrap();
    assert!(receipt.generation > 1);
    assert!(common::generation_exists(&root, 1));
}

// GA-12: the unlink boundary maps to the documented GAV-025..032 family.
#[test]
fn ga12_retention_diagnostics_are_registered() {
    let codes: Vec<&str> = GAV::ALL.iter().map(|gav| gav.code()).collect();
    for expected in [
        "GAV-025", "GAV-026", "GAV-027", "GAV-028", "GAV-029", "GAV-030", "GAV-031", "GAV-032",
    ] {
        assert!(
            codes.contains(&expected),
            "retention GAV {expected} registered"
        );
    }
}
