//! Per-stream append-only audit records with per-stream `AuditSeq` and a
//! tamper-evident draft hash chain.
//!
//! There is deliberately no global audit sequence and no total order across
//! streams. [`AuditSeq`] is a distinct type from any journal sequence; the
//! two namespaces can never be mixed through a shared function signature.

use crate::AuditError;
use crate::evidence::{PrimaryEvidenceRef, screen_sensitive};
use crate::integrity::{
    DraftAuditDigest, INTERNAL_AUDIT_SHA256_DRAFT, genesis_digest, hash_frames,
};
use std::collections::{BTreeMap, BTreeSet};

/// Partition identity of one audit stream (v6 §24.20). All fields are draft;
/// formal wire types remain unregistered.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AuditStreamKey {
    /// Security boundary (e.g. the internal authority domain).
    pub security_boundary: String,
    /// Audit category.
    pub audit_category: String,
    /// Retention class name (retention durations themselves stay unruled).
    pub retention_class: String,
}

impl AuditStreamKey {
    /// Constructor with sensitive-material screening.
    ///
    /// # Errors
    /// AUV-002 on sensitive material in the key.
    pub fn new(
        security_boundary: &str,
        audit_category: &str,
        retention_class: &str,
    ) -> Result<Self, AuditError> {
        for part in [security_boundary, audit_category, retention_class] {
            screen_sensitive(part)?;
        }
        Ok(Self {
            security_boundary: security_boundary.to_string(),
            audit_category: audit_category.to_string(),
            retention_class: retention_class.to_string(),
        })
    }

    /// Stable identity material for the genesis digest.
    #[must_use]
    pub fn identity_material(&self) -> String {
        format!(
            "{}|{}|{}",
            self.security_boundary, self.audit_category, self.retention_class
        )
    }
}

/// Per-stream contiguous sequence starting at 1. Not a journal sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuditSeq(pub u64);

impl AuditSeq {
    /// The first sequence value.
    #[must_use]
    pub const fn first() -> Self {
        AuditSeq(1)
    }

    /// The next value; overflow is impossible for in-memory test histories.
    #[must_use]
    pub fn next(self) -> Self {
        AuditSeq(self.0 + 1)
    }

    /// Numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// The semantic core of an audit record (the "event core").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecordCore {
    /// Machine record type (closed internal vocabulary).
    pub record_type: String,
    /// References to the primary evidence this narrative is built from.
    pub primary_evidence_refs: Vec<PrimaryEvidenceRef>,
    /// Narrative category; screened for sensitive material.
    pub narrative_category: String,
    /// Idempotency key of the append request.
    pub idempotency_key: String,
}

/// The envelope carrying ordering and chain linkage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecordEnvelope {
    /// Owning stream.
    pub stream: AuditStreamKey,
    /// Per-stream sequence.
    pub seq: AuditSeq,
    /// Previous record digest (genesis for the first record).
    pub previous_digest: DraftAuditDigest,
    /// Internal writer identity (test/draft label).
    pub writer_identity: String,
    /// Integrity class marker.
    pub digest_class: &'static str,
}

/// One append-only audit record with its computed draft digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    /// Event core.
    pub core: AuditRecordCore,
    /// Envelope.
    pub envelope: AuditRecordEnvelope,
    /// Draft chain digest over core + envelope + previous digest.
    pub digest: DraftAuditDigest,
}

/// The current chain head of one stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditChainHead {
    /// Owning stream.
    pub stream: AuditStreamKey,
    /// Last appended sequence.
    pub seq: AuditSeq,
    /// Last record digest.
    pub digest: DraftAuditDigest,
}

fn record_digest(
    stream: &AuditStreamKey,
    seq: AuditSeq,
    previous: &DraftAuditDigest,
    core: &AuditRecordCore,
) -> DraftAuditDigest {
    let ref_material = core
        .primary_evidence_refs
        .iter()
        .map(|reference| {
            format!(
                "{}:{}:{}:{}",
                reference.evidence_kind,
                reference.source_crate,
                reference.identity_reference,
                reference.evidence_digest.as_hex()
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    hash_frames(
        "af-audit-runtime/record/1-draft",
        &[
            stream.identity_material().as_bytes(),
            seq.raw().to_string().as_bytes(),
            previous.as_hex().as_bytes(),
            core.record_type.as_bytes(),
            ref_material.as_bytes(),
            core.narrative_category.as_bytes(),
            core.idempotency_key.as_bytes(),
        ],
    )
}

/// Record categories that claim repair/correction or pre-action protected
/// authority. A general append may never emit one of these: only a sealed
/// [`ProtectedAppendPermit`] minted after the category-specific authority
/// checks can drive [`AuditStream::append_protected`] (INV-P27-03, TBV-018).
pub const PROTECTED_RECORD_CATEGORIES: [&str; 3] =
    ["AUDIT_BACKFILL", "AUDIT_CORRECTION", "PRE_ACTION_DURABLE"];

/// Whether a record type belongs to the protected category set.
#[must_use]
pub fn is_protected_category(record_type: &str) -> bool {
    PROTECTED_RECORD_CATEGORIES.contains(&record_type)
}

/// The closed set of protected operations (P28). A permit is always scoped
/// to exactly one operation kind; a string category can never mint one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectedOperation {
    /// Repair/backfill append driven by a repair authority proof.
    RepairBackfill,
    /// Correction append driven by structured correction authority.
    Correction,
    /// Pre-action durable append driven by the admission/recorder gate.
    PreActionDurable,
}

impl ProtectedOperation {
    /// Record category string this operation emits.
    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::RepairBackfill => "AUDIT_BACKFILL",
            Self::Correction => "AUDIT_CORRECTION",
            Self::PreActionDurable => "PRE_ACTION_DURABLE",
        }
    }

    /// Parse a protected record category into its operation.
    #[must_use]
    pub fn from_category(record_type: &str) -> Option<Self> {
        match record_type {
            "AUDIT_BACKFILL" => Some(Self::RepairBackfill),
            "AUDIT_CORRECTION" => Some(Self::Correction),
            "PRE_ACTION_DURABLE" => Some(Self::PreActionDurable),
            _ => None,
        }
    }
}

/// How a sealed permit was minted. Authority-issued permits come from the
/// crate-internal operation paths; test-only permits always trace to a
/// `TestAuthoritySourceRegistry` handle and can never be presented as
/// production write authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectedPermitProvenance {
    /// Minted by a crate-internal operation authority (repair/correction/
    /// pre-action issuer after its structured checks).
    AuthorityIssued,
    /// Minted against a TEST_ONLY registry handle in deterministic tests.
    TestOnlyHandle,
}

impl ProtectedPermitProvenance {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthorityIssued => "AUTHORITY_ISSUED",
            Self::TestOnlyHandle => "TEST_ONLY_HANDLE",
        }
    }
}

/// Operation-scoped identity material sealed into a protected append permit
/// (P28 INV-P28-03, P29 INV-P29-02). Private fields: callers cannot rebind a
/// permit to another operation, stream, revision or record material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedOperationBinding {
    operation_id: String,
    authority_reference: String,
    stream_identity: String,
    authority_revision: u64,
    /// P29: fingerprint of the exact record material the permit may back.
    record_binding: String,
}

impl ProtectedOperationBinding {
    /// Bound operation identity (repair op / correction op / protected action).
    #[must_use]
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }

    /// Structured authority reference (proof/correction/admission id).
    #[must_use]
    pub fn authority_reference(&self) -> &str {
        &self.authority_reference
    }

    /// Stream identity material the permit is bound to.
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }

    /// Authority revision captured at issuance.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }

    /// P29: fingerprint of the record material bound at issuance.
    #[must_use]
    pub fn record_binding(&self) -> &str {
        &self.record_binding
    }
}

/// Sealed permit proving one protected-category append went through its
/// operation-level authority path. Private fields, no public literal
/// constructor and no string-only factory:
///
/// - the three `for_*` constructors are `pub(crate)` and used exclusively by
///   the repair ledger, correction authority and pre-action recorder;
/// - [`Self::for_test_with_handle`] requires a P27 registry-issued
///   [`crate::authority_source::VerifiedAuthoritySnapshotHandle`], so an
///   arbitrary non-empty string can no longer create write qualification
///   (P28 INV-P28-01, PAV-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedAppendPermit {
    operation: ProtectedOperation,
    binding: ProtectedOperationBinding,
    provenance: ProtectedPermitProvenance,
}

impl ProtectedAppendPermit {
    /// Crate-internal constructor for a repair/backfill append.
    pub(crate) fn for_repair(
        proof_id_hex: &str,
        operation_id: &str,
        stream_identity: &str,
        authority_revision: u64,
        record_binding: &str,
    ) -> Self {
        Self {
            operation: ProtectedOperation::RepairBackfill,
            binding: ProtectedOperationBinding {
                operation_id: operation_id.to_string(),
                authority_reference: format!("repair-proof:{proof_id_hex}"),
                stream_identity: stream_identity.to_string(),
                authority_revision,
                record_binding: record_binding.to_string(),
            },
            provenance: ProtectedPermitProvenance::AuthorityIssued,
        }
    }

    /// Crate-internal constructor for a correction append.
    pub(crate) fn for_correction(
        authority_id: &str,
        operation: &str,
        stream_identity: &str,
        authority_revision: u64,
        record_binding: &str,
    ) -> Self {
        Self {
            operation: ProtectedOperation::Correction,
            binding: ProtectedOperationBinding {
                operation_id: operation.to_string(),
                authority_reference: format!("correction-authority:{authority_id}"),
                stream_identity: stream_identity.to_string(),
                authority_revision,
                record_binding: record_binding.to_string(),
            },
            provenance: ProtectedPermitProvenance::AuthorityIssued,
        }
    }

    /// Crate-internal constructor for a pre-action protected append.
    pub(crate) fn for_pre_action(
        permit_id: &str,
        action_id: &str,
        stream_identity: &str,
        authority_revision: u64,
        record_binding: &str,
    ) -> Self {
        Self {
            operation: ProtectedOperation::PreActionDurable,
            binding: ProtectedOperationBinding {
                operation_id: action_id.to_string(),
                authority_reference: format!("admission-permit:{permit_id}"),
                stream_identity: stream_identity.to_string(),
                authority_revision,
                record_binding: record_binding.to_string(),
            },
            provenance: ProtectedPermitProvenance::AuthorityIssued,
        }
    }

    /// TEST_ONLY constructor for deterministic fixtures. A P27
    /// registry-issued handle is mandatory, so a bare string cannot
    /// self-authorize; the permit is permanently marked
    /// [`ProtectedPermitProvenance::TestOnlyHandle`] and can never be claimed
    /// as production write authority (PAV-002). P29 additionally seals the
    /// exact record material fingerprint, which the consumption entry
    /// revalidates (PCV-016).
    #[must_use]
    pub fn for_test_with_handle(
        operation: ProtectedOperation,
        operation_id: &str,
        authority_reference: &str,
        stream_identity: &str,
        authority_revision: u64,
        record_binding: &str,
        handle: &crate::authority_source::VerifiedAuthoritySnapshotHandle,
    ) -> Self {
        // The handle is consumed only as a provenance witness: its existence
        // proves a TEST_ONLY registry publication. Live resolution happens at
        // the consumption point, not at permit construction (PCV-003/007/008).
        let _ = handle.source_revision();
        Self {
            operation,
            binding: ProtectedOperationBinding {
                operation_id: operation_id.to_string(),
                authority_reference: authority_reference.to_string(),
                stream_identity: stream_identity.to_string(),
                authority_revision,
                record_binding: record_binding.to_string(),
            },
            provenance: ProtectedPermitProvenance::TestOnlyHandle,
        }
    }

    /// Operation this permit authorizes.
    #[must_use]
    pub const fn operation(&self) -> ProtectedOperation {
        self.operation
    }

    /// Record category string this permit authorizes.
    #[must_use]
    pub fn category(&self) -> &str {
        self.operation.category()
    }

    /// Sealed operation binding.
    #[must_use]
    pub const fn binding(&self) -> &ProtectedOperationBinding {
        &self.binding
    }

    /// Permit provenance.
    #[must_use]
    pub const fn provenance(&self) -> ProtectedPermitProvenance {
        self.provenance
    }

    /// Whether this is a TEST_ONLY permit (never production authority).
    #[must_use]
    pub const fn is_test_only(&self) -> bool {
        matches!(self.provenance, ProtectedPermitProvenance::TestOnlyHandle)
    }
}

/// One append-only stream. Appends use compare-and-set on the expected head;
/// a stale writer can never overwrite an existing chain.
#[derive(Debug, Clone)]
pub struct AuditStream {
    key: AuditStreamKey,
    genesis: DraftAuditDigest,
    records: Vec<AuditRecord>,
    idempotency: BTreeMap<String, AuditSeq>,
    idempotency_material: BTreeMap<String, String>,
}

impl AuditStream {
    /// Creates an empty stream whose genesis is bound to its identity.
    #[must_use]
    pub fn new(key: AuditStreamKey) -> Self {
        let genesis = genesis_digest(&key.identity_material());
        Self {
            genesis,
            key,
            records: Vec::new(),
            idempotency: BTreeMap::new(),
            idempotency_material: BTreeMap::new(),
        }
    }

    /// P33 crate-internal reconstruction from persisted, independently
    /// validated records. The full chain/sequence/digest rules are re-run
    /// (never trusted from the snapshot) and the idempotency indexes are
    /// rebuilt deterministically from the record cores.
    ///
    /// # Errors
    /// AUV-004/AUV-005/AUV-006 on any integrity inconsistency.
    pub(crate) fn from_persisted(
        key: AuditStreamKey,
        records: Vec<AuditRecord>,
    ) -> Result<Self, AuditError> {
        Self::verify_record_material(&key, &records)?;
        let mut idempotency = BTreeMap::new();
        let mut idempotency_material = BTreeMap::new();
        for record in &records {
            idempotency.insert(record.core.idempotency_key.clone(), record.envelope.seq);
            idempotency_material.insert(
                record.core.idempotency_key.clone(),
                Self::idempotency_fingerprint(&record.core),
            );
        }
        let genesis = genesis_digest(&key.identity_material());
        Ok(Self {
            key,
            genesis,
            records,
            idempotency,
            idempotency_material,
        })
    }

    /// Stream identity.
    #[must_use]
    pub fn key(&self) -> &AuditStreamKey {
        &self.key
    }

    /// Genesis digest.
    #[must_use]
    pub fn genesis(&self) -> &DraftAuditDigest {
        &self.genesis
    }

    /// Current head, if any record exists.
    #[must_use]
    pub fn head(&self) -> Option<AuditChainHead> {
        self.records.last().map(|record| AuditChainHead {
            stream: self.key.clone(),
            seq: record.envelope.seq,
            digest: record.digest.clone(),
        })
    }

    /// All records in append order.
    #[must_use]
    pub fn records(&self) -> &[AuditRecord] {
        &self.records
    }

    /// Crate-internal mutable access used exclusively by the
    /// compile-time-isolated fault injection module (P19 hardening). The
    /// whole fault module is `#[cfg(test)]`, so this accessor does not
    /// exist in release artifacts and no `pub` path can reach it.
    #[cfg(test)]
    pub(crate) fn records_mut_internal(&mut self) -> &mut Vec<AuditRecord> {
        &mut self.records
    }

    /// Pure read-only validator over independently supplied record
    /// material (P19 strategy B): external callers build tampered
    /// *copies* through the public record types and ask the same chain
    /// rules to verify them, without any mutable-history API.
    ///
    /// # Errors
    /// AUV-004/AUV-005/AUV-006 on any stream, linkage, sequence or digest
    /// inconsistency in the supplied material.
    pub fn verify_record_material(
        key: &AuditStreamKey,
        records: &[AuditRecord],
    ) -> Result<(), AuditError> {
        let genesis = genesis_digest(&key.identity_material());
        let mut previous = genesis;
        let mut expected_seq = AuditSeq::first();
        let mut seen: BTreeSet<AuditSeq> = BTreeSet::new();
        for record in records {
            if record.envelope.stream != *key {
                return Err(AuditError::CrossStreamSequence {
                    detail: "record stream identity does not match the validated key".to_string(),
                });
            }
            if record.envelope.seq != expected_seq {
                return Err(AuditError::AuditChainBroken {
                    detail: format!(
                        "sequence gap/duplicate: expected {}, got {}",
                        expected_seq.raw(),
                        record.envelope.seq.raw()
                    ),
                });
            }
            if !seen.insert(record.envelope.seq) {
                return Err(AuditError::AuditChainBroken {
                    detail: "duplicate audit sequence inside one stream".to_string(),
                });
            }
            if record.envelope.previous_digest != previous {
                return Err(AuditError::AuditChainBroken {
                    detail: format!("previous-digest link broken at seq {}", expected_seq.raw()),
                });
            }
            let recomputed = record_digest(key, record.envelope.seq, &previous, &record.core);
            if recomputed != record.digest {
                return Err(AuditError::HashMaterialMismatch {
                    detail: format!("record digest mismatch at seq {}", expected_seq.raw()),
                });
            }
            previous = record.digest.clone();
            expected_seq = expected_seq.next();
        }
        Ok(())
    }

    /// Number of records (also the last sequence).
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the stream is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Appends one general (non-protected) audit record under
    /// compare-and-set. A record that claims a protected category
    /// (`AUDIT_BACKFILL`/`AUDIT_CORRECTION`/`PRE_ACTION_DURABLE`) is
    /// rejected: those categories require a sealed
    /// [`ProtectedAppendPermit`] through [`Self::append_protected`], so a
    /// string marker alone can never fabricate authorized repair history
    /// (INV-P27-03, TBV-018).
    ///
    /// `expected_head` must be `None` for the first append and the current
    /// head afterwards. Duplicate idempotency keys with identical material
    /// return the existing record; same key with different material fails.
    ///
    /// # Errors
    /// TBV-018 on a protected category without a permit; AUV-005 on stale
    /// head / chain break, AUV-002 on bad material.
    pub fn append(
        &mut self,
        expected_head: Option<&AuditChainHead>,
        writer_identity: &str,
        core: AuditRecordCore,
    ) -> Result<AuditRecord, AuditError> {
        if is_protected_category(&core.record_type) {
            return Err(AuditError::ProtectedAppendRequiresPermit {
                detail: format!(
                    "record type {} requires a sealed ProtectedAppendPermit (TBV-018)",
                    core.record_type
                ),
            });
        }
        self.append_inner(expected_head, writer_identity, core)
    }

    /// Appends one protected-category record. P29: this mechanical entry is
    /// crate-internal. External and internal callers route through
    /// [`crate::consumption::PermitConsumptionLedger::consume_and_append`],
    /// which revalidates the full operation binding (operation, authority,
    /// revision, material, run/epoch) against the live state owner before
    /// the append. The category (PAV-008) and stream (PAV-010) checks stay
    /// here as defense-in-depth alongside the structural/head/idempotency
    /// rules of the general append.
    ///
    /// # Errors
    /// TBV-018/PAV on a category or stream mismatch; AUV-005/AUV-002 on the
    /// underlying append failures.
    pub(crate) fn append_protected(
        &mut self,
        expected_head: Option<&AuditChainHead>,
        writer_identity: &str,
        core: AuditRecordCore,
        permit: &ProtectedAppendPermit,
    ) -> Result<AuditRecord, AuditError> {
        if permit.category() != core.record_type {
            return Err(AuditError::ProtectedAppendRequiresPermit {
                detail: format!(
                    "permit authorizes {} but record claims {} (TBV-018/PAV-008)",
                    permit.category(),
                    core.record_type
                ),
            });
        }
        if !is_protected_category(&core.record_type) {
            return Err(AuditError::ProtectedAppendRequiresPermit {
                detail: format!(
                    "protected permit cannot back general category {} (TBV-018)",
                    core.record_type
                ),
            });
        }
        if permit.binding().stream_identity() != self.key.identity_material() {
            return Err(AuditError::ProtectedAppendRequiresPermit {
                detail: format!(
                    "permit is bound to stream {} but append targets {} (PAV-010)",
                    permit.binding().stream_identity(),
                    self.key.identity_material()
                ),
            });
        }
        self.append_inner(expected_head, writer_identity, core)
    }

    /// Shared append mechanics (screening, idempotency, head CAS, digest).
    fn append_inner(
        &mut self,
        expected_head: Option<&AuditChainHead>,
        writer_identity: &str,
        core: AuditRecordCore,
    ) -> Result<AuditRecord, AuditError> {
        screen_sensitive(writer_identity)?;
        screen_sensitive(&core.narrative_category)?;
        if core.primary_evidence_refs.is_empty()
            || core.primary_evidence_refs.iter().any(|reference| {
                reference.evidence_kind.is_empty() || reference.identity_reference.is_empty()
            })
        {
            return Err(AuditError::AuditMasqueradesPrimaryEvidence {
                detail: "audit records require concrete primary evidence references".to_string(),
            });
        }

        // Idempotency: same key + same material is a redelivery, not a
        // second record.
        if let Some(existing_seq) = self.idempotency.get(&core.idempotency_key) {
            let prior_material = self
                .idempotency_material
                .get(&core.idempotency_key)
                .expect("idempotency material recorded with its key");
            let current_material = Self::idempotency_fingerprint(&core);
            if prior_material != &current_material {
                return Err(AuditError::AuditChainBroken {
                    detail: format!(
                        "idempotency key {} reused with different material",
                        core.idempotency_key
                    ),
                });
            }
            return self
                .records
                .iter()
                .find(|record| record.envelope.seq == *existing_seq)
                .cloned()
                .ok_or_else(|| AuditError::AuditChainBroken {
                    detail: "idempotency index points at a missing record".to_string(),
                });
        }

        // Compare-and-set on the expected head (stale writer rejection).
        match (expected_head, self.head()) {
            (None, None) => {}
            (Some(expected), Some(actual)) if expected == &actual => {}
            _ => {
                return Err(AuditError::AuditChainBroken {
                    detail: "stale or mismatched expected head; append rejected".to_string(),
                });
            }
        }

        let seq = self
            .records
            .last()
            .map_or(AuditSeq::first(), |record| record.envelope.seq.next());
        let previous = self
            .records
            .last()
            .map_or(self.genesis.clone(), |record| record.digest.clone());
        let digest = record_digest(&self.key, seq, &previous, &core);
        let record = AuditRecord {
            envelope: AuditRecordEnvelope {
                stream: self.key.clone(),
                seq,
                previous_digest: previous,
                writer_identity: writer_identity.to_string(),
                digest_class: INTERNAL_AUDIT_SHA256_DRAFT,
            },
            core,
            digest,
        };
        self.idempotency
            .insert(record.core.idempotency_key.clone(), seq);
        self.idempotency_material.insert(
            record.core.idempotency_key.clone(),
            Self::idempotency_fingerprint(&record.core),
        );
        self.records.push(record.clone());
        Ok(record)
    }

    fn idempotency_fingerprint(core: &AuditRecordCore) -> String {
        let refs = core
            .primary_evidence_refs
            .iter()
            .map(|reference| {
                format!(
                    "{}@{}#{}",
                    reference.evidence_kind,
                    reference.source_crate,
                    reference.evidence_digest.as_hex()
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        format!("{}|{}|{}", core.record_type, core.narrative_category, refs)
    }

    /// Recomputes every digest and linkage from the stored records.
    ///
    /// # Errors
    /// AUV-005 on any linkage, sequence or digest break.
    pub fn verify_chain(&self) -> Result<(), AuditError> {
        Self::verify_record_material(&self.key, &self.records)
    }
}

/// Container of independent streams. It exposes no cross-stream ordering
/// API, so a global audit total order is unrepresentable.
#[derive(Debug, Clone, Default)]
pub struct AuditStreams {
    streams: BTreeMap<AuditStreamKey, AuditStream>,
}

impl AuditStreams {
    /// Creates an empty container.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens (or returns) the stream for one key.
    pub fn open(&mut self, key: &AuditStreamKey) -> &mut AuditStream {
        self.streams
            .entry(key.clone())
            .or_insert_with(|| AuditStream::new(key.clone()));
        self.streams.get_mut(key).expect("stream just opened")
    }

    /// Gets a stream.
    #[must_use]
    pub fn get(&self, key: &AuditStreamKey) -> Option<&AuditStream> {
        self.streams.get(key)
    }

    /// Number of streams.
    #[must_use]
    pub fn stream_count(&self) -> usize {
        self.streams.len()
    }

    /// Verifies every contained chain independently.
    ///
    /// # Errors
    /// The first chain failure observed.
    pub fn verify_all(&self) -> Result<(), AuditError> {
        for stream in self.streams.values() {
            stream.verify_chain()?;
        }
        Ok(())
    }
}
