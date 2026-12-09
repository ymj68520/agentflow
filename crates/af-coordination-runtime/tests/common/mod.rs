//! Shared P9 fixtures: frozen universes, worker snapshots, ready work,
//! scheduler wiring and a P5 ownership store.

#![allow(dead_code)]

use af_coordination_runtime::capability::WorkerSnapshot;
use af_coordination_runtime::identity::RegionId;
use af_coordination_runtime::*;
use af_durability::{ExecutionEpoch, RunIdentity};
use af_execution::model::{
    ComputeQuantityKind, ExecutionRequirements, RegionRef, SandboxLevel, TrustDomainRef,
};
use af_execution::universe::{
    ExecutionCapabilityUniverse, ExecutionUniverses, RegionUniverse, RuntimeProfileUniverse,
    TrustDomainUniverse,
};
use af_worker_protocol::WorkerId;
use std::collections::BTreeMap;

pub const TENANT_A: &str = "tenant-a";
pub const TENANT_B: &str = "tenant-b";
pub const REGION_A: &str = "region-a";
pub const REGION_B: &str = "region-b";
pub const TRUST_DOMAIN: &str = "trust/core";

pub fn tenant(name: &str) -> TenantId {
    TenantId(name.to_owned())
}

pub fn region(name: &str) -> RegionId {
    RegionId(name.to_owned())
}

pub fn worker(name: &str) -> WorkerId {
    WorkerId(name.to_owned())
}

pub fn region_ref(name: &str) -> RegionRef {
    RegionRef {
        catalog: "regions.test@1".to_owned(),
        name: name.to_owned(),
    }
}

fn trust_ref() -> TrustDomainRef {
    TrustDomainRef {
        catalog: "trust.test@1".to_owned(),
        name: TRUST_DOMAIN.to_owned(),
    }
}

/// Universes recognizing the fixture capability/region/trust/profile
/// vocabulary.
pub fn universes() -> ExecutionUniverses {
    let mut capabilities = ExecutionCapabilityUniverse::new();
    capabilities
        .recognize(
            &af_execution::model::ExecutionCapabilityRef {
                catalog: "cap.test@1".to_owned(),
                name: "browser".to_owned(),
            },
            "1",
            std::iter::empty::<af_execution::model::CapabilityAttribute>(),
        )
        .unwrap();
    let mut trust_domains = TrustDomainUniverse::new();
    trust_domains.recognize(trust_ref()).unwrap();
    let mut regions = RegionUniverse::new();
    regions.recognize(region_ref(REGION_A)).unwrap();
    regions.recognize(region_ref(REGION_B)).unwrap();
    regions
        .recognize_compatibility(region_ref(REGION_A), region_ref(REGION_A))
        .unwrap();
    regions
        .recognize_compatibility(region_ref(REGION_B), region_ref(REGION_B))
        .unwrap();
    let runtime_profiles = RuntimeProfileUniverse::new();
    ExecutionUniverses {
        capabilities,
        trust_domains,
        regions,
        runtime_profiles,
    }
}

/// Basic requirements every fixture worker satisfies.
pub fn requirements(region: &str) -> ExecutionRequirements {
    ExecutionRequirements {
        capabilities: vec![capability::capability_requirement(
            "cap.test@1",
            "browser",
            "1",
            vec![],
        )],
        quantities: vec![capability::quantity_requirement(
            ComputeQuantityKind::CpuMillicores,
            100,
        )],
        sandbox: Some(capability::sandbox_requirement(SandboxLevel::Strong)),
        trust_domain: Some(trust_ref()),
        region_residency: Some(capability::residency_requirement(
            vec![region_ref(region)],
            vec![region_ref(region)],
        )),
        runtime_profile: None,
        implementation_abis: vec![],
        soft_preferences: vec![],
    }
}

fn profile(region: &str) -> af_execution::profile::StaticExecutorProfile {
    af_execution::profile::StaticExecutorProfile {
        capabilities: vec![capability::static_capability("cap.test@1", "browser", "1")],
        quantities: vec![capability::static_quantity(
            ComputeQuantityKind::CpuMillicores,
            500,
        )],
        sandbox: Some(SandboxLevel::Strong),
        trust_domain: Some(trust_ref()),
        execution_region: Some(region_ref(region)),
        residency_regions: vec![region_ref(region)],
        runtime_profile: None,
        implementation_abis: vec![],
    }
}

pub fn worker_snapshot(name: &str, region_name: &str, slots: u32, load: u8) -> WorkerSnapshot {
    WorkerSnapshot {
        worker: worker(name),
        region: region(region_name),
        trust_domain: ("trust.test@1".to_owned(), TRUST_DOMAIN.to_owned()),
        profile: profile(region_name),
        total_slots: slots,
        used_slots: 0,
        load_pct: load,
        warm: vec![],
        cost_rank: 1,
        available: true,
    }
}

pub fn registry_with(workers: Vec<WorkerSnapshot>) -> WorkerRegistry {
    let mut registry = WorkerRegistry::default();
    for snapshot in workers {
        registry.register(snapshot);
    }
    registry
}

pub fn ready_work(
    key: &str,
    tenant_name: &str,
    region_name: &str,
    priority: Priority,
) -> ReadyWork {
    ReadyWork {
        key: key.to_owned(),
        command_id_hex: format!("command/{key}"),
        tenant: tenant(tenant_name),
        hierarchy: vec![HierarchyNode(format!("project/{tenant_name}"))],
        priority,
        requirements: requirements(region_name),
        soft: SoftInputs::default(),
        safety_tags: vec!["safety/baseline".to_owned()],
    }
}

pub fn eligibility_allowing(tenants: &[&str]) -> EligibilityPolicy {
    let mut policy = EligibilityPolicy::new();
    policy.require_safety_tag("safety/baseline");
    for tenant in tenants {
        policy.allow_tenant(*tenant);
    }
    policy
}

pub fn quota_with(limits: Vec<(&str, QuotaLimit)>) -> QuotaLedger {
    let mut quota = QuotaLedger::default();
    for (tenant, limit) in limits {
        quota.set_limit((*tenant).to_owned(), limit);
    }
    quota
}

/// A fully-wired scheduler plus its components for assertions.
pub struct SchedulerHarness {
    pub quota: QuotaLedger,
    pub eligibility: EligibilityPolicy,
    pub queue: HierarchicalFairQueue,
    pub registry: WorkerRegistry,
    pub universes: af_execution::universe::ExecutionUniverses,
    pub admission: AdmissionController,
    pub work: BTreeMap<String, ReadyWork>,
}

impl SchedulerHarness {
    pub fn new(workers: Vec<WorkerSnapshot>) -> Self {
        let registry = registry_with(workers);
        let universes = universes();
        let mut admission = AdmissionController::default();
        for snapshot in registry.all() {
            admission.declare_worker(&snapshot.worker, snapshot.total_slots);
        }
        Self {
            quota: quota_with(vec![
                (TENANT_A, QuotaLimit::default()),
                (TENANT_B, QuotaLimit::default()),
            ]),
            eligibility: eligibility_allowing(&[TENANT_A, TENANT_B]),
            queue: HierarchicalFairQueue::default(),
            registry,
            universes,
            admission,
            work: BTreeMap::new(),
        }
    }

    pub fn register_work(&mut self, item: ReadyWork) {
        self.work.insert(item.key.clone(), item);
    }

    pub fn submit_and_tick(&mut self, item: ReadyWork) -> Vec<SchedulingOutcome> {
        let mut scheduler = Scheduler::new(
            &mut self.quota,
            &self.eligibility,
            &mut self.queue,
            &self.registry,
            &self.universes,
            &mut self.admission,
        );
        scheduler.submit(&item).expect("eligible");
        self.work.insert(item.key.clone(), item);
        scheduler.tick(&self.work)
    }
}

/// A fresh P5 store for ownership tests (RunStarted at seq 1, no owner).
pub fn durability_store() -> af_durability::DurabilityStore {
    let mut store = af_durability::DurabilityStore::new(RunIdentity {
        run_id: "run-p9-1".to_owned(),
        epoch: ExecutionEpoch(0),
    });
    store.initialize_run().expect("RunStarted");
    store
}
