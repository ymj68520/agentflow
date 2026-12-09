//! SPEC P9 §6/§16.A.7–A.8: hard/soft placement, determinism and the
//! scheduler's authority boundary.

mod common;

use af_coordination_runtime::*;
use af_execution::model::{
    ComputeQuantityKind, ComputeQuantityRequirement, ExecutionRequirements, RegionRef,
    SandboxLevel, SandboxRequirement, TrustDomainRef,
};
use common::*;

fn requirements_in(region: &str) -> ExecutionRequirements {
    requirements(region)
}

#[test]
fn hard_constraint_region_mismatch_rejects_placement() {
    let registry = registry_with(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let result = matcher.select("work-1", &requirements_in(REGION_B), &SoftInputs::default());
    assert!(matches!(
        result,
        Err(PlacementCondition::HardRejected { .. } | PlacementCondition::NoMatchingWorker)
    ));
}

#[test]
fn hard_constraint_capacity_waiting_condition() {
    let mut snapshot = worker_snapshot("w-a", REGION_A, 1, 10);
    snapshot.used_slots = 1;
    let registry = registry_with(vec![snapshot]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let result = matcher.select("work-1", &requirements_in(REGION_A), &SoftInputs::default());
    assert!(matches!(result, Err(PlacementCondition::WaitingCapacity)));
}

#[test]
fn soft_preference_does_not_break_hard_constraint() {
    // Cheaper worker exists in region-b, but residency pins region-a.
    let mut cheap = worker_snapshot("w-cheap", REGION_B, 2, 10);
    cheap.cost_rank = 0;
    let expensive = worker_snapshot("w-exp", REGION_A, 2, 10);
    let registry = registry_with(vec![cheap, expensive]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let soft = SoftInputs {
        max_cost_rank: Some(0),
        ..Default::default()
    };
    let decision = matcher
        .select("work-1", &requirements_in(REGION_A), &soft)
        .expect("region-a worker selected despite soft cost preference");
    assert_eq!(decision.region.0, REGION_A);
}

#[test]
fn deterministic_tie_break_on_equal_scores() {
    let a = worker_snapshot("w-a", REGION_A, 2, 10);
    let b = worker_snapshot("w-b", REGION_A, 2, 10);
    let registry = registry_with(vec![a, b]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let first = matcher
        .select("work-1", &requirements_in(REGION_A), &SoftInputs::default())
        .unwrap();
    let second = matcher
        .select("work-2", &requirements_in(REGION_A), &SoftInputs::default())
        .unwrap();
    // Same inputs, same stable choice (worker id byte order).
    assert_eq!(first.worker, second.worker);
    assert_eq!(first.worker.0, "w-a");
}

#[test]
fn lower_load_wins_among_hard_eligible_workers() {
    let busy = worker_snapshot("w-busy", REGION_A, 2, 90);
    let idle = worker_snapshot("w-idle", REGION_A, 2, 5);
    let registry = registry_with(vec![busy, idle]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let decision = matcher
        .select("work-1", &requirements_in(REGION_A), &SoftInputs::default())
        .unwrap();
    assert_eq!(decision.worker.0, "w-idle");
}

#[test]
fn unavailable_worker_is_not_selected() {
    let mut snapshot = worker_snapshot("w-a", REGION_A, 2, 10);
    snapshot.available = false;
    let mut registry = registry_with(vec![snapshot]);
    assert!(registry.set_available(&worker("w-a"), false));
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let result = matcher.select("work-1", &requirements_in(REGION_A), &SoftInputs::default());
    assert!(matches!(result, Err(PlacementCondition::NoMatchingWorker)));
}

#[test]
fn physical_placement_does_not_change_semantic_decision() {
    // The same ready work placed on two different worker sets yields the
    // same frozen requirements proof; worker/region never enter the
    // semantic identity (test asserts the proof variant is constant).
    let universes = universes();
    let req = requirements_in(REGION_A);
    let registry_one = registry_with(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    let registry_two = registry_with(vec![worker_snapshot("w-other", REGION_A, 4, 40)]);
    let d1 = PlacementMatcher::new(&registry_one, &universes)
        .select("work-1", &req, &SoftInputs::default())
        .unwrap();
    let d2 = PlacementMatcher::new(&registry_two, &universes)
        .select("work-1", &req, &SoftInputs::default())
        .unwrap();
    assert_eq!(
        format!("{:?}", d1.hard_proof),
        format!("{:?}", d2.hard_proof)
    );
    assert_ne!(
        d1.worker, d2.worker,
        "placement differs, proof stays identical"
    );
}

#[test]
fn scheduler_never_owns_security_envelope() {
    // The matcher only reads worker snapshots and requirements; it has no
    // EffectGrant/SemanticBudget handle (compile-time boundary asserted
    // by the module API surface — here we verify placement output carries
    // no grant/budget fields).
    let registry = registry_with(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    let universes = universes();
    let decision = PlacementMatcher::new(&registry, &universes)
        .select("work-1", &requirements_in(REGION_A), &SoftInputs::default())
        .unwrap();
    // PlacementDecision fields are limited to id/work/region/proof/score.
    let debug = format!("{decision:?}");
    assert!(!debug.contains("grant"));
    assert!(!debug.to_lowercase().contains("budget"));
}

#[test]
fn stronger_sandbox_requirement_rejects_weak_worker() {
    let mut req = requirements_in(REGION_A);
    req.sandbox = Some(SandboxRequirement {
        minimum: SandboxLevel::Strong,
    });
    // Build a worker whose profile offers only Basic sandbox.
    let mut weak = worker_snapshot("w-weak", REGION_A, 2, 10);
    weak.profile.sandbox = Some(SandboxLevel::Basic);
    let registry = registry_with(vec![weak]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    assert!(matches!(
        matcher.select("work-1", &req, &SoftInputs::default()),
        Err(PlacementCondition::HardRejected { .. })
    ));
}

#[test]
fn trust_domain_mismatch_is_a_hard_rejection() {
    let mut snapshot = worker_snapshot("w-a", REGION_A, 2, 10);
    snapshot.trust_domain = ("trust.test@1".to_owned(), "other-domain".to_owned());
    snapshot.profile.trust_domain = Some(TrustDomainRef {
        catalog: "trust.test@1".to_owned(),
        name: "other-domain".to_owned(),
    });
    let registry = registry_with(vec![snapshot]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    assert!(matches!(
        matcher.select("work-1", &requirements_in(REGION_A), &SoftInputs::default()),
        Err(PlacementCondition::HardRejected { .. })
    ));
}

#[test]
fn gpu_quantity_shortfall_rejects() {
    let mut req = requirements_in(REGION_A);
    req.quantities.push(ComputeQuantityRequirement {
        kind: ComputeQuantityKind::GpuCount,
        minimum: 2,
    });
    // The fixture worker declares CPU only (no GPU descriptor).
    let registry = registry_with(vec![worker_snapshot("w-a", REGION_A, 2, 10)]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    assert!(matches!(
        matcher.select("work-1", &req, &SoftInputs::default()),
        Err(PlacementCondition::HardRejected { .. })
    ));
}

#[test]
fn preferred_region_soft_match_scores_higher() {
    let a = worker_snapshot("w-a", REGION_A, 2, 10);
    let b = worker_snapshot("w-b", REGION_A, 2, 10);
    let registry = registry_with(vec![a.clone(), b]);
    let universes = universes();
    let matcher = PlacementMatcher::new(&registry, &universes);
    let soft = SoftInputs {
        preferred_region: Some(region(REGION_A)),
        ..Default::default()
    };
    let decision = matcher
        .select("work-1", &requirements_in(REGION_A), &soft)
        .unwrap();
    assert!(decision.soft_score >= 2);
    let _ = RegionRef {
        catalog: "regions.test@1".to_owned(),
        name: REGION_A.to_owned(),
    };
}
