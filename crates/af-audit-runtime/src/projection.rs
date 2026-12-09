//! Primary-evidence → audit narrative projection and rebuildable search
//! index.
//!
//! The projection is a derived, disposable view: it can be rebuilt from the
//! append-only stream at any time, it never writes back to primary evidence
//! and it refuses to synthesize authorization facts without evidence.

use crate::AuditError;
use crate::evidence::PrimaryEvidenceRef;
use crate::stream::{AuditRecord, AuditStream};
use std::collections::BTreeMap;

/// Input for one narrative projection step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditProjectionInput {
    /// Primary evidence this narrative references.
    pub evidence_refs: Vec<PrimaryEvidenceRef>,
    /// Narrative category.
    pub narrative_category: String,
}

impl AuditProjectionInput {
    /// Validates one projection input before it reaches the recorder.
    ///
    /// # Errors
    /// AUV-002 when the input would synthesize a fact without evidence.
    pub fn validate_input(&self) -> Result<(), AuditError> {
        if self.evidence_refs.is_empty() {
            return Err(AuditError::AuditMasqueradesPrimaryEvidence {
                detail: "no narrative may be synthesized without primary evidence".to_string(),
            });
        }
        crate::evidence::screen_sensitive(&self.narrative_category)
    }
}

/// One queryable narrative row derived from an audit record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditNarrativeRecord {
    /// Stream-local sequence.
    pub seq: u64,
    /// Record type.
    pub record_type: String,
    /// Narrative category.
    pub narrative_category: String,
    /// Referenced evidence kinds.
    pub evidence_kinds: Vec<String>,
}

/// The derived audit projection plus its search index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditProjection {
    narratives: Vec<AuditNarrativeRecord>,
    index: BTreeMap<String, Vec<u64>>,
}

impl AuditProjection {
    /// Builds the projection from existing stream records. No new
    /// authorization fact is created: records without evidence cannot exist
    /// in the stream, and this function never invents any.
    #[must_use]
    pub fn from_stream(stream: &AuditStream) -> Self {
        let mut narratives = Vec::new();
        let mut index: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for record in stream.records() {
            Self::index_record(&mut narratives, &mut index, record);
        }
        Self { narratives, index }
    }

    fn index_record(
        narratives: &mut Vec<AuditNarrativeRecord>,
        index: &mut BTreeMap<String, Vec<u64>>,
        record: &AuditRecord,
    ) {
        let narrative = AuditNarrativeRecord {
            seq: record.envelope.seq.raw(),
            record_type: record.core.record_type.clone(),
            narrative_category: record.core.narrative_category.clone(),
            evidence_kinds: record
                .core
                .primary_evidence_refs
                .iter()
                .map(|reference| reference.evidence_kind.clone())
                .collect(),
        };
        for kind in &narrative.evidence_kinds {
            index.entry(kind.clone()).or_default().push(narrative.seq);
        }
        narratives.push(narrative);
    }

    /// All narrative rows in sequence order.
    #[must_use]
    pub fn narratives(&self) -> &[AuditNarrativeRecord] {
        &self.narratives
    }

    /// Looks up sequences referencing one evidence kind.
    #[must_use]
    pub fn sequences_for_evidence(&self, evidence_kind: &str) -> Vec<u64> {
        self.index.get(evidence_kind).cloned().unwrap_or_default()
    }

    /// Drops and rebuilds the whole projection from the stream. The stream
    /// itself is untouched.
    #[must_use]
    pub fn rebuild(stream: &AuditStream) -> Self {
        Self::from_stream(stream)
    }
}
