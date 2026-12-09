//! Deterministic test-only fault injection for integrity testing.
//!
//! # Compile-time isolation (P19 hardening)
//!
//! This module is private to the crate and every item is `pub(crate)`:
//! release dependents cannot name the module path or mutate appended
//! history. External callers verify tamper scenarios through the public
//! pure validator [`crate::stream::AuditStream::verify_record_material`]
//! over independently constructed record copies (strategy B), while
//! crate-internal `#[cfg(test)]` tests use these hooks directly
//! (strategy A). There is no `test-support` feature that could leak the
//! hooks into a release `--all-features` build.

use crate::integrity::DraftAuditDigest;
use crate::stream::{AuditSeq, AuditStream};

fn index_of(seq: AuditSeq) -> usize {
    usize::try_from(seq.raw() - 1).expect("audit seq starts at 1")
}

/// Overwrites one record's narrative category (payload tamper).
pub(crate) fn tamper_record_narrative(stream: &mut AuditStream, seq: AuditSeq, narrative: &str) {
    let index = index_of(seq);
    stream.records_mut_internal()[index]
        .core
        .narrative_category
        .replace_range(.., narrative);
}

/// Deletes a record at a historical position (middle-delete tamper).
pub(crate) fn delete_record(stream: &mut AuditStream, seq: AuditSeq) {
    let index = index_of(seq);
    stream.records_mut_internal().remove(index);
}

/// Swaps two records (reorder tamper).
pub(crate) fn swap_records(stream: &mut AuditStream, first: AuditSeq, second: AuditSeq) {
    let first_index = index_of(first);
    let second_index = index_of(second);
    stream
        .records_mut_internal()
        .swap(first_index, second_index);
}

/// Overwrites a previous-digest link.
pub(crate) fn tamper_previous_digest(
    stream: &mut AuditStream,
    seq: AuditSeq,
    bogus: DraftAuditDigest,
) {
    let index = index_of(seq);
    stream.records_mut_internal()[index]
        .envelope
        .previous_digest = bogus;
}

/// Removes the last record (truncation; detectable only with a trusted
/// reference head).
pub(crate) fn truncate_last(stream: &mut AuditStream) {
    stream.records_mut_internal().pop();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::PrimaryEvidenceRef;
    use crate::integrity::frame_hash;
    use crate::stream::{AuditRecordCore, AuditStreamKey};

    fn key() -> AuditStreamKey {
        AuditStreamKey::new("boundary-a", "fault", "retain-standard").unwrap()
    }

    fn reference(seed: &str) -> PrimaryEvidenceRef {
        let hex = frame_hash("test", seed.as_bytes()).as_hex().to_string();
        PrimaryEvidenceRef::new("EffectReceipt", "af-effect-runtime", seed, &hex).unwrap()
    }

    fn seeded_stream(n: usize) -> crate::stream::AuditStream {
        let mut stream = crate::stream::AuditStream::new(key());
        for index in 1..=n {
            let core = AuditRecordCore {
                record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                primary_evidence_refs: vec![reference(&format!("r{index}"))],
                narrative_category: "n".to_string(),
                idempotency_key: format!("k{index}"),
            };
            stream.append(stream.head().as_ref(), "w", core).unwrap();
        }
        stream
    }

    #[test]
    fn crate_private_hooks_detect_each_tamper_family() {
        let mut payload = seeded_stream(3);
        tamper_record_narrative(&mut payload, AuditSeq(2), "x");
        assert_eq!(payload.verify_chain().unwrap_err().code(), "AUV-006");

        let mut deleted = seeded_stream(4);
        delete_record(&mut deleted, AuditSeq(2));
        assert_eq!(deleted.verify_chain().unwrap_err().code(), "AUV-005");

        let mut reordered = seeded_stream(3);
        swap_records(&mut reordered, AuditSeq(1), AuditSeq(2));
        assert_eq!(reordered.verify_chain().unwrap_err().code(), "AUV-005");

        let mut linked = seeded_stream(3);
        let foreign = AuditStreamKey::new("z", "z", "r").unwrap();
        tamper_previous_digest(
            &mut linked,
            AuditSeq(1),
            crate::integrity::genesis_digest(&foreign.identity_material()),
        );
        assert_eq!(linked.verify_chain().unwrap_err().code(), "AUV-005");

        let mut truncated = seeded_stream(4);
        let trusted_head = truncated.head().unwrap();
        truncate_last(&mut truncated);
        truncated.verify_chain().unwrap();
        assert_ne!(truncated.head().unwrap(), trusted_head);
    }
}
