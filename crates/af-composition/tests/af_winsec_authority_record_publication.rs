#![forbid(unsafe_code)]
//! N2-02 §4.3/§4.4 acceptance: how the host authority record is published.
//!
//! Three properties are checked, each one a way a publication can be wrong:
//!
//! * the record is written under the product's own private rule, not merely next to
//!   a file that happens to be private;
//! * a publication leaves no transient object behind and never leaves the record
//!   absent, so a reader either sees the previous record or the new one;
//! * a legacy protected-secret record is only declassified in a synthetic sandbox —
//!   a real store is refused and left untouched, because rewriting it would
//!   silently change recorded execution authority.

use std::path::{Path, PathBuf};

use af_composition::durable_takeover::{
    HostRootClass, R32_HOST_AUTHORITY_LEAF, R32_HOST_AUTHORITY_SCHEMA,
    R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD, R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY,
    R32_HOST_AUTHORITY_VERSION_METADATA_ONLY, R32HostAuthority,
    legacy_authority_record_transition_allowed,
};
use serde_json::{Value, json};

const MAX_RECORD_BYTES: u64 = 1 << 20;

fn unique_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |value| value.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "af-winn2-record-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp work directory");
    dir
}

fn read_record(sandbox: &Path) -> Value {
    let text = std::fs::read_to_string(sandbox.join(R32_HOST_AUTHORITY_LEAF))
        .expect("authority record readable");
    serde_json::from_str(&text).expect("authority record is JSON")
}

#[test]
fn the_authority_record_is_written_under_the_product_private_rule() {
    let sandbox = unique_dir("rule");
    let _authority = R32HostAuthority::open_test_sandbox(&sandbox).expect("sandbox authority");

    let record = sandbox.join(R32_HOST_AUTHORITY_LEAF);
    let report = af_composition::platform::verify_private_host_file_typed(&record, MAX_RECORD_BYTES)
        .expect("the authority record must satisfy the declared private rule");
    assert!(
        !report.is_empty(),
        "the verification must describe the observed rule, not just succeed"
    );

    // The record must not claim a storage form it does not have.
    let value = read_record(&sandbox);
    assert_eq!(value["schema"], R32_HOST_AUTHORITY_SCHEMA);
    if af_composition::platform::may_persist_authority_secret() {
        assert!(value.get("secret_hex").is_some());
    } else {
        assert!(value.get("secret_hex").is_none());
        assert_eq!(
            value[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD],
            json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY)
        );
    }
}

#[test]
fn a_publication_leaves_no_transient_object_behind() {
    let sandbox = unique_dir("staging");
    let _authority = R32HostAuthority::open_test_sandbox(&sandbox).expect("sandbox authority");

    let leftovers: Vec<String> = std::fs::read_dir(&sandbox)
        .expect("sandbox readable")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".r32-tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "a publication must not leave a staging file behind: {leftovers:?}"
    );
    assert!(
        sandbox.join(R32_HOST_AUTHORITY_LEAF).is_file(),
        "the published record must exist"
    );
}

#[test]
fn the_record_inside_an_adopted_private_directory_keeps_both_rules() {
    let sandbox = unique_dir("adopted");
    // This is the real host shape: the launcher establishes the directory rule first
    // and the record is written inside it.
    af_composition::platform::ensure_private_host_directory(&sandbox, true)
        .expect("the product adopts its own directory");
    let _authority = R32HostAuthority::open_test_sandbox(&sandbox).expect("sandbox authority");

    let directory_rule = af_composition::platform::verify_private_host_directory(&sandbox)
        .expect("the directory keeps its rule");
    assert!(!directory_rule.is_empty());
    af_composition::platform::verify_private_host_file_typed(
        &sandbox.join(R32_HOST_AUTHORITY_LEAF),
        MAX_RECORD_BYTES,
    )
    .expect("the record keeps its rule");
}

#[test]
fn a_real_store_class_is_never_migrated_automatically() {
    assert!(
        legacy_authority_record_transition_allowed(HostRootClass::TestSandbox),
        "a synthetic sandbox may be declassified automatically"
    );
    for class in [
        HostRootClass::FormalHost,
        HostRootClass::UserInstallRoot,
        HostRootClass::ReadOnlyR31Root,
    ] {
        assert!(
            !legacy_authority_record_transition_allowed(class),
            "{class:?} is a real store class and must never be migrated automatically"
        );
    }
}

#[test]
fn a_legacy_record_in_a_sandbox_is_declassified_without_ever_losing_the_object() {
    if af_composition::platform::may_persist_authority_secret() {
        // On a basis that may persist the secret there is nothing to declassify; the
        // legacy form is rejected instead, which the platform suite already covers.
        return;
    }
    let sandbox = unique_dir("legacy");
    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("baseline record");
    let record_path = sandbox.join(R32_HOST_AUTHORITY_LEAF);

    let mut record = read_record(&sandbox);
    record["version"] = json!(2);
    record["secret_hex"] = json!("b".repeat(64));
    if let Some(object) = record.as_object_mut() {
        object.remove(R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD);
    }
    std::fs::write(&record_path, record.to_string()).expect("legacy record written");
    assert!(record_path.is_file());

    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("legacy record declassified");

    assert!(
        record_path.is_file(),
        "publication must never leave the record absent, not even briefly"
    );
    let after = read_record(&sandbox);
    assert_eq!(
        after["version"],
        json!(R32_HOST_AUTHORITY_VERSION_METADATA_ONLY),
        "the declassified record must carry the metadata-only version"
    );
    assert!(
        after.get("secret_hex").is_none(),
        "the unprotected secret must stop existing at rest"
    );
    assert_eq!(
        after[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD],
        json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY)
    );
    af_composition::platform::verify_private_host_file_typed(&record_path, MAX_RECORD_BYTES)
        .expect("the declassified record must still satisfy the private rule");
}

#[test]
fn the_grant_binding_survives_a_declassification() {
    if af_composition::platform::may_persist_authority_secret() {
        return;
    }
    let sandbox = unique_dir("grant");
    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("baseline record");
    let record_path = sandbox.join(R32_HOST_AUTHORITY_LEAF);
    let before = read_record(&sandbox);
    let grant = before["grant_id"].clone();
    let digest = before["grant_body_sha256"].clone();
    let root = before["approved_root"].clone();

    let mut legacy = before.clone();
    legacy["version"] = json!(2);
    legacy["secret_hex"] = json!("c".repeat(64));
    if let Some(object) = legacy.as_object_mut() {
        object.remove(R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD);
    }
    std::fs::write(&record_path, legacy.to_string()).expect("legacy record written");

    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("declassified");
    let after = read_record(&sandbox);
    assert_eq!(after["grant_id"], grant, "declassification must not change the grant");
    assert_eq!(after["grant_body_sha256"], digest, "nor the grant body digest");
    assert_eq!(after["approved_root"], root, "nor the recorded root");
}
