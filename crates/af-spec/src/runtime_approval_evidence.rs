//! P15 approval packet updates.
//!
//! The P14 six packets stay byte-identical on disk; this module adds the
//! P15 split: AP-01 separates the authorized ND-01 direction from the
//! ND-02 hold, and AP-02 separates the authorized ND-03/ND-11 primitive
//! directions from the unapproved version scope. No packet is ratified and
//! the P14 packet projection is never rewritten.
//!
//! # Status: APPROVAL EVIDENCE / NOT A DECISION REGISTER

use crate::runtime_schema_closure::DirectionAuthorization;
use serde::{Deserialize, Serialize};

/// P15 packet review status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum P15PacketStatus {
    /// Direction authorized; detailed candidate constraints now reviewable.
    DirectionAuthorized,
    /// Explicitly held for further verification.
    OnHold,
    /// Blocked on another decision.
    BlockedOnDecision,
    /// Deferred because normative sources are missing.
    DeferredMissingSource,
    /// An external gate must open first.
    ExternalGateRequired,
}

impl P15PacketStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            P15PacketStatus::DirectionAuthorized => "DIRECTION_AUTHORIZED",
            P15PacketStatus::OnHold => "ON_HOLD",
            P15PacketStatus::BlockedOnDecision => "BLOCKED_ON_DECISION",
            P15PacketStatus::DeferredMissingSource => "DEFERRED_MISSING_SOURCE",
            P15PacketStatus::ExternalGateRequired => "EXTERNAL_GATE_REQUIRED",
        }
    }
}

/// One P15 approval item (a split-out piece of a P14 packet).
#[derive(Debug, Clone, Copy)]
pub struct P15ApprovalItem {
    /// Stable item id.
    pub item_id: &'static str,
    /// P14 packet this refines.
    pub p14_packet: &'static str,
    /// Decision covered.
    pub decision_id: &'static str,
    /// Candidate whose direction is recorded.
    pub candidate_id: &'static str,
    /// Direction authorization.
    pub authorization: DirectionAuthorization,
    /// What is now reviewable.
    pub reviewable_evidence: &'static [&'static str],
    /// What remains explicitly unapproved.
    pub unapproved: &'static [&'static str],
    /// Next human decision needed.
    pub next_decision: &'static str,
    /// P15 status.
    pub status: P15PacketStatus,
}

/// The P15 split items. Every P14 packet is represented; the splits only
/// make direction-vs-hold boundaries machine-readable.
pub const P15_APPROVAL_ITEMS: &[P15ApprovalItem] = &[
    P15ApprovalItem {
        item_id: "P15-AP01-A",
        p14_packet: "AP-01",
        decision_id: "ND-01",
        candidate_id: "ND-01/C-B",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        reviewable_evidence: &[
            "five-field candidate record contract with 14 attributes each",
            "executable semantic exclusion boundary (SCV-007)",
            "mutation invariants and independent Experiment A oracle",
        ],
        unapproved: &[
            "formal field_no allocation",
            "exact wire bytes",
            "PlanCoreDigest golden update",
        ],
        next_decision: "adjudicate the candidate field constraints and authorize AFIDL numbering",
        status: P15PacketStatus::DirectionAuthorized,
    },
    P15ApprovalItem {
        item_id: "P15-AP01-B",
        p14_packet: "AP-01",
        decision_id: "ND-02",
        candidate_id: "ND-02/C-B",
        authorization: DirectionAuthorization::OnHold,
        reviewable_evidence: &[
            "three-policy simulator over seven fixtures plus conflict input",
            "ten-dimension impact matrix",
            "LockGraph/PlanCore divergence demonstration",
        ],
        unapproved: &[
            "REJECT/NORMALIZE/PRESERVE selection",
            "edge identity machine definition",
            "any change to P3 LockGraph::build",
        ],
        next_decision: "choose the duplicate-edge policy with the simulator evidence",
        status: P15PacketStatus::OnHold,
    },
    P15ApprovalItem {
        item_id: "P15-AP02-A",
        p14_packet: "AP-02",
        decision_id: "ND-03",
        candidate_id: "ND-03/C-B",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        reviewable_evidence: &[
            "15-row candidate/committed placement matrix",
            "ten bidirectional negative cases with stable codes",
            "candidate forbidden-field guard including writer fence",
        ],
        unapproved: &[
            "formal AFIDL types for either record",
            "field_no allocation",
            "promotion of the P5 candidate struct",
        ],
        next_decision: "adjudicate the authority matrix and authorize record numbering",
        status: P15PacketStatus::DirectionAuthorized,
    },
    P15ApprovalItem {
        item_id: "P15-AP02-B",
        p14_packet: "AP-02",
        decision_id: "ND-11",
        candidate_id: "ND-11/C-A",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        reviewable_evidence: &[
            "u32 primitive and unknown-version fail-closed execution",
            "three-scope comparison and resolution candidate",
            "seven replay-safety rules",
        ],
        unapproved: &[
            "envelope/payload-type/family scope selection",
            "merging scopes into one field",
            "upcaster registration",
        ],
        next_decision: "choose the version scope (must stay co-located with ND-03 review)",
        status: P15PacketStatus::DirectionAuthorized,
    },
    P15ApprovalItem {
        item_id: "P15-AP03-A",
        p14_packet: "AP-03",
        decision_id: "ND-06",
        candidate_id: "ND-06/C-A",
        authorization: DirectionAuthorization::NotAuthorized,
        reviewable_evidence: &[
            "preliminary six-field EventKey candidate",
            "takeover invariance and dedupe relationship checks",
        ],
        unapproved: &[
            "formal EventKey schema",
            "ND-10 domain ruling",
            "formal completion while ND-03 is open",
        ],
        next_decision: "re-review after ND-03 field closure",
        status: P15PacketStatus::BlockedOnDecision,
    },
    P15ApprovalItem {
        item_id: "P15-AP03-B",
        p14_packet: "AP-03",
        decision_id: "ND-10",
        candidate_id: "ND-10/*",
        authorization: DirectionAuthorization::NotAuthorized,
        reviewable_evidence: &["P14 domain-confusion analysis retained unchanged"],
        unapproved: &[
            "domain reuse with prefix",
            "15th dedicated domain",
            "composite tag structure",
        ],
        next_decision: "normative ruling after ND-06",
        status: P15PacketStatus::BlockedOnDecision,
    },
    P15ApprovalItem {
        item_id: "P15-AP04",
        p14_packet: "AP-04",
        decision_id: "ND-09",
        candidate_id: "ND-09/C-A",
        authorization: DirectionAuthorization::NotAuthorized,
        reviewable_evidence: &["P14 hard dependency ND-09 -> ND-04 retained"],
        unapproved: &["formal payload digest", "upcaster implementation"],
        next_decision: "wait for ND-04 payload schema",
        status: P15PacketStatus::BlockedOnDecision,
    },
    P15ApprovalItem {
        item_id: "P15-AP05",
        p14_packet: "AP-05",
        decision_id: "ND-04/ND-05/ND-07/ND-08",
        candidate_id: "*",
        authorization: DirectionAuthorization::NotAuthorized,
        reviewable_evidence: &["P14 missing-source gap inventory retained unchanged"],
        unapproved: &[
            "failure vocabulary",
            "MigrationApplied fields",
            "event-id derivation",
            "time semantics",
        ],
        next_decision: "retrieve/author the missing normative sources",
        status: P15PacketStatus::DeferredMissingSource,
    },
    P15ApprovalItem {
        item_id: "P15-AP06",
        p14_packet: "AP-06",
        decision_id: "ND-12",
        candidate_id: "ND-12/C-A",
        authorization: DirectionAuthorization::NotAuthorized,
        reviewable_evidence: &["seven prose mappings stay documentation-only"],
        unapproved: &["wire alias", "compatibility manifest"],
        next_decision: "NORMATIVE_RETRIEVAL then COMPATIBILITY approval",
        status: P15PacketStatus::ExternalGateRequired,
    },
];

const PACKETS_P15_SCHEMA: &str = "agentflow.internal.approval-packets-p15/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn packets_p15_schema() -> &'static str {
    PACKETS_P15_SCHEMA
}

/// Renders the P15 approval packet projection.
#[must_use]
pub fn approval_packets_p15_json() -> String {
    let items: Vec<serde_json::Value> = P15_APPROVAL_ITEMS
        .iter()
        .map(|item| {
            serde_json::json!({
                "item_id": item.item_id,
                "p14_packet": item.p14_packet,
                "decision_id": item.decision_id,
                "candidate_id": item.candidate_id,
                "authorization": item.authorization.as_str(),
                "reviewable_evidence": item.reviewable_evidence,
                "unapproved": item.unapproved,
                "next_decision": item.next_decision,
                "status": item.status.as_str(),
                "ratified": false,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": PACKETS_P15_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "p14_projection_preserved": true,
        "item_count": P15_APPROVAL_ITEMS.len(),
        "items": items,
        "ratified_items": 0,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("P15 packet projection serializes");
    rendered.push('\n');
    rendered
}
