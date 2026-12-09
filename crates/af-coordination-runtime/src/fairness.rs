//! Deterministic Hierarchical Fair Queue (v6 L1518-1527 hierarchy:
//! Organization → Project → Workflow → Run). The exact algorithm is an
//! internal implementation choice (v6 L3995); this model uses weighted
//! round-robin with a strict quota gate and a controlled priority
//! enumeration. Fairness is a separate check from quota and priority;
//! high priority cannot starve another tenant (bounded by deterministic
//! cycling), but no unconditional starvation-free guarantee is made
//! under unbounded high-priority load (assumption recorded in the report).

use crate::governance::Priority;
use crate::identity::{HierarchyNode, TenantId};
use std::collections::{BTreeMap, VecDeque};

/// One queued ready-work item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedWork {
    pub key: String,
    pub tenant: TenantId,
    pub hierarchy: Vec<HierarchyNode>,
    pub priority: Priority,
    /// Insertion sequence for stable FIFO within equal priority.
    pub sequence: u64,
}

/// Hierarchical round-robin queue with deterministic dequeue order:
/// tenant round-robin → priority desc → sequence asc.
#[derive(Debug, Default)]
pub struct HierarchicalFairQueue {
    /// Tenant → work items in arrival order.
    per_tenant: BTreeMap<String, VecDeque<QueuedWork>>,
    /// Round-robin cursor over tenant ids (sorted).
    tenant_cycle: Vec<String>,
    cursor: usize,
    sequence: u64,
}

impl HierarchicalFairQueue {
    pub fn enqueue(&mut self, work: QueuedWork) -> u64 {
        let sequence = self.sequence;
        let mut item = work;
        item.sequence = sequence;
        let tenant = item.tenant.0.clone();
        if !self.tenant_cycle.contains(&tenant) {
            self.tenant_cycle.push(tenant.clone());
            self.tenant_cycle.sort();
        }
        self.per_tenant.entry(tenant).or_default().push_back(item);
        self.sequence += 1;
        sequence
    }

    /// Dequeues the next item under fair round-robin: advance the tenant
    /// cursor, take that tenant's highest-priority oldest item, and rotate
    /// the cursor so the same tenant cannot be picked twice in a row while
    /// other tenants have work.
    pub fn dequeue(&mut self) -> Option<QueuedWork> {
        if self.tenant_cycle.is_empty() {
            return None;
        }
        let n = self.tenant_cycle.len();
        for _ in 0..n {
            let tenant = self.tenant_cycle[self.cursor % n].clone();
            self.cursor = (self.cursor + 1) % n;
            if let Some(queue) = self.per_tenant.get_mut(&tenant) {
                if let Some(position) = Self::highest_priority_index(queue) {
                    return queue.remove(position);
                }
            }
        }
        None
    }

    fn highest_priority_index(queue: &VecDeque<QueuedWork>) -> Option<usize> {
        queue
            .iter()
            .enumerate()
            .min_by(|(i, a), (j, b)| {
                b.priority
                    .cmp(&a.priority)
                    .then_with(|| a.sequence.cmp(&b.sequence))
                    .then_with(|| i.cmp(j))
            })
            .map(|(index, _)| index)
    }

    /// Removes a cancelled work item; releases its queue position so the
    /// capacity it occupied can be reused (fairness/capacity separation).
    pub fn cancel(&mut self, key: &str) -> bool {
        let mut removed = false;
        for queue in self.per_tenant.values_mut() {
            let before = queue.len();
            queue.retain(|item| item.key != key);
            if queue.len() != before {
                removed = true;
            }
        }
        self.tenant_cycle
            .retain(|tenant| self.per_tenant.get(tenant).is_some_and(|q| !q.is_empty()));
        if self.cursor >= self.tenant_cycle.len() {
            self.cursor = 0;
        }
        removed
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.per_tenant.values().map(VecDeque::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn tenant_depth(&self, tenant: &TenantId) -> usize {
        self.per_tenant.get(&tenant.0).map_or(0, VecDeque::len)
    }

    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.per_tenant
            .values()
            .any(|queue| queue.iter().any(|item| item.key == key))
    }
}
