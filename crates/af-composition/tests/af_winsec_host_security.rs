//! AF-WIN-SEC dedicated acceptance: plain-host security material.
//!
//! Scope: what the ordinary (non-durable) host actually persists, and whether
//! the product only does so where it can state and enforce a protection basis.
//!
//! The invariant this target exists to prove:
//!
//! * a host **authority secret** is written to a file only where the product
//!   itself enforces the file mode (`0600`) and re-verifies it on open;
//! * where that enforcement does not exist (Windows today: see approval request
//!   AF-WIN-05-CLOSURE-AR-02A) the authority secret lives in memory only and the
//!   on-disk record is metadata, so no unprotected secret exists at rest;
//! * a legacy record that a candidate build wrote with an unprotected secret is
//!   declassified instead of being trusted or silently ignored;
//! * host material can only live in the one fixed per-user data root below the
//!   canonical profile base, and resolution - not the string form - is compared,
//!   so a planted directory junction is refused;
//! * the authority type never renders its secret through `Debug`.
//!
//! Every test uses its own directory under the process temp directory. Nothing
//! here reads another account's data, and no cross-user access is attempted.

use std::path::PathBuf;

use af_composition::durable_takeover::{
    R32_HOST_AUTHORITY_LEAF, R32_HOST_AUTHORITY_SCHEMA,
    R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD, R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY,
    R32_HOST_AUTHORITY_VERSION_METADATA_ONLY, R32_HOST_AUTHORITY_VERSION_PROTECTED, R32_GRANT_ID,
    R32HostAuthority,
};
use af_composition::platform::{
    enforce_confinement_under, may_persist_authority_secret, private_material_basis,
    private_material_basis_id, user_data_root_leaf, PrivateMaterialBasis,
};
use serde_json::{Value, json};

/// One fresh directory under the process temp directory.
fn unique_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |value| value.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "af-winsec-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp work directory");
    dir
}

fn read_record(sandbox: &std::path::Path) -> Value {
    let text = std::fs::read_to_string(sandbox.join(R32_HOST_AUTHORITY_LEAF))
        .expect("authority record readable");
    serde_json::from_str(&text).expect("authority record is JSON")
}

#[test]
fn private_material_basis_follows_the_audited_platform_declaration() {
    use af_audit_runtime::platform_authority::{Capability, Support, support_of};

    let declared = support_of(Capability::PrivateFileProtection);
    let basis = private_material_basis();
    match declared {
        Support::Available => {
            assert_eq!(
                basis,
                PrivateMaterialBasis::ProductEnforcedMode,
                "an available private-file capability must mean product-enforced mode"
            );
            assert!(
                may_persist_authority_secret(),
                "a product-enforced basis is what allows an authority secret to be persisted"
            );
        }
        // AF-WIN-NEXT2 / AR-02A: a surrogate is only reported as product-enforced
        // when the mechanism that backs it is actually compiled into this build.
        Support::Surrogate if af_composition::platform::private_material_mechanism_id() == "windows_dacl" => {
            assert_eq!(
                basis,
                PrivateMaterialBasis::ProductEnforcedWindowsDacl,
                "the Windows DACL adapter is a product-enforced basis"
            );
            assert!(
                !may_persist_authority_secret(),
                "AR-02A protects the object but must not reopen authority-secret persistence: the \
                 metadata-only record decision (B06) is retained deliberately"
            );
        }
        _ => {
            assert_eq!(
                basis,
                PrivateMaterialBasis::ProfileAclInherited,
                "an unavailable or unbacked private-file capability must never be reported as \
                 product-enforced"
            );
            assert!(
                !may_persist_authority_secret(),
                "an authority secret may only be persisted where the product enforces the protection"
            );
        }
    }
    assert!(
        !private_material_basis_id().is_empty(),
        "the basis must have a stable identifier for evidence"
    );
    assert!(
        !af_composition::platform::private_material_mechanism_id().is_empty(),
        "the mechanism must have a stable identifier for evidence"
    );
}

#[test]
fn confinement_accepts_only_the_fixed_per_user_data_root() {
    let base = unique_dir("confine-base");
    let root = base.join(user_data_root_leaf());
    std::fs::create_dir_all(&root).expect("data root");
    let converged = enforce_confinement_under(&base, &root).expect("the fixed leaf is admitted");
    assert!(
        converged.ends_with(user_data_root_leaf()),
        "the resolved root must keep the fixed leaf: {}",
        converged.display()
    );

    let elsewhere = base.join("NotTheFixedRoot");
    std::fs::create_dir_all(&elsewhere).expect("unrelated directory");
    let refusal = enforce_confinement_under(&base, &elsewhere)
        .expect_err("an arbitrary directory must be refused");
    assert!(
        refusal.contains("fixed per-user data root"),
        "refusal must name the fixed root: {refusal}"
    );

    let missing = base.join(user_data_root_leaf()).join("does-not-exist");
    assert!(
        enforce_confinement_under(&base, &missing).is_err(),
        "an unresolvable root must be refused, not assumed"
    );
}

#[cfg(windows)]
#[test]
fn a_planted_junction_cannot_relocate_the_data_root() {
    let base = unique_dir("junction-base");
    let outside = unique_dir("junction-outside");
    let planted = base.join(user_data_root_leaf());
    if let Some(parent) = planted.parent() {
        std::fs::create_dir_all(parent).expect("leaf parents");
    }
    let created = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&planted)
        .arg(&outside)
        .status()
        .expect("junction creation runs");
    assert!(
        created.success(),
        "mklink /J must succeed for this test to mean anything"
    );
    assert!(
        planted.exists(),
        "the junction must be visible as a directory"
    );
    let refusal = enforce_confinement_under(&base, &planted)
        .expect_err("a junction that redirects the data root must be refused");
    assert!(
        refusal.contains("fixed per-user data root"),
        "refusal must name the fixed root: {refusal}"
    );
    let _ = std::fs::remove_dir(&planted);
}

#[test]
fn authority_record_stores_a_secret_only_where_the_product_can_protect_it() {
    let sandbox = unique_dir("authority");
    let authority = R32HostAuthority::open_test_sandbox(&sandbox)
        .expect("isolated test sandbox authority opens");
    assert_eq!(
        authority.root_class(),
        af_composition::durable_takeover::HostRootClass::TestSandbox,
        "the sandbox must be admitted as exactly that class"
    );

    let path = sandbox.join(R32_HOST_AUTHORITY_LEAF);
    let text = std::fs::read_to_string(&path).expect("record exists on disk");
    let record = read_record(&sandbox);

    assert_eq!(
        record["schema"], R32_HOST_AUTHORITY_SCHEMA,
        "the record schema is a frozen identifier"
    );
    assert_eq!(record["grant_id"], R32_GRANT_ID, "the record names its grant");

    if may_persist_authority_secret() {
        assert_eq!(record["version"], json!(R32_HOST_AUTHORITY_VERSION_PROTECTED));
        let secret = record["secret_hex"].as_str().expect("protected record");
        assert_eq!(secret.len(), 64, "the protected secret is 32 bytes of hex");
        assert!(
            record.get(R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD).is_none(),
            "a protected record does not claim memory-only storage"
        );
    } else {
        assert_eq!(
            record["version"],
            json!(R32_HOST_AUTHORITY_VERSION_METADATA_ONLY)
        );
        assert!(
            record.get("secret_hex").is_none(),
            "no authority secret may be persisted where the product cannot protect it"
        );
        assert_eq!(
            record[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD],
            json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY)
        );
        assert!(
            !text.contains("secret_hex"),
            "the on-disk bytes must not even mention a stored secret"
        );
    }
}

#[test]
fn reopening_an_admitted_sandbox_keeps_the_declared_storage_form() {
    let sandbox = unique_dir("reopen");
    let first = R32HostAuthority::open_test_sandbox(&sandbox).expect("first open");
    let second = R32HostAuthority::open_test_sandbox(&sandbox).expect("second open");
    if may_persist_authority_secret() {
        assert_eq!(
            first.sanitized_identity_digest(),
            second.sanitized_identity_digest(),
            "reopening must not change the sanitized identity of a protected authority"
        );
    } else {
        // Honest consequence of storing no secret: the identity is per-process
        // and receipts signed by an earlier process stay unverifiable, so the
        // durable restore gates stay closed instead of trusting a stale key.
        assert_ne!(
            first.sanitized_identity_digest(),
            second.sanitized_identity_digest(),
            "without a persisted secret the authority identity must not be stable across opens"
        );
    }
    assert_eq!(
        read_record(&sandbox)["version"],
        json!(if may_persist_authority_secret() {
            R32_HOST_AUTHORITY_VERSION_PROTECTED
        } else {
            R32_HOST_AUTHORITY_VERSION_METADATA_ONLY
        }),
        "reopening must not change the declared storage form"
    );
}

#[test]
fn a_legacy_unprotected_record_is_declassified_instead_of_trusted() {
    let sandbox = unique_dir("legacy");
    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("baseline record");
    let path = sandbox.join(R32_HOST_AUTHORITY_LEAF);
    let mut record = read_record(&sandbox);

    // Rewrite the record in the shape an earlier candidate build produced on a
    // platform without enforced private files: the secret sat next to the
    // metadata with no protection basis at all.
    record["version"] = json!(2);
    record["secret_hex"] = json!("a".repeat(64));
    if let Some(object) = record.as_object_mut() {
        object.remove(R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD);
    }
    std::fs::write(&path, record.to_string()).expect("legacy record written");

    let reopened = R32HostAuthority::open_test_sandbox(&sandbox);
    if may_persist_authority_secret() {
        // On a platform that enforces 0600 the synthetic record is rejected
        // because the file mode does not prove protection.
        assert!(
            reopened.is_err(),
            "a record with an unproven file mode must be refused"
        );
    } else {
        let _ = reopened.expect("the legacy record must be declassified, not rejected");
        let after = read_record(&sandbox);
        assert_eq!(
            after["version"],
            json!(R32_HOST_AUTHORITY_VERSION_METADATA_ONLY),
            "the legacy record must be rewritten in the metadata-only form"
        );
        assert!(
            after.get("secret_hex").is_none(),
            "the unprotected secret must stop existing at rest"
        );
        assert_eq!(
            after[R32_HOST_AUTHORITY_SECRET_STORAGE_FIELD],
            json!(R32_HOST_AUTHORITY_SECRET_STORAGE_MEMORY_ONLY)
        );
    }
}

#[test]
fn debug_rendering_never_discloses_the_authority_secret() {
    let sandbox = unique_dir("debug");
    let authority = R32HostAuthority::open_test_sandbox(&sandbox).expect("sandbox authority");
    let rendered = format!("{authority:?}");
    assert!(
        rendered.contains("[REDACTED]"),
        "Debug must mark the secret field: {rendered}"
    );
    let longest_hex_run = rendered
        .split(|character: char| !character.is_ascii_hexdigit())
        .map(str::len)
        .max()
        .unwrap_or(0);
    assert!(
        longest_hex_run < 64,
        "Debug must not print a 32-byte hex secret (longest run {longest_hex_run})"
    );
}

#[test]
fn default_profile_classification_matches_the_environment() {
    let base = af_composition::platform::canonical_user_base_dir().expect("user base resolves");
    let reported = af_composition::platform::base_is_default_profile();
    #[cfg(windows)]
    {
        let profile = std::env::var("USERPROFILE").unwrap_or_default();
        let expected_base = std::path::Path::new(&profile).join("AppData").join("Local");
        let expected = expected_base
            .canonicalize()
            .map(|path| path == base)
            .unwrap_or(false);
        assert_eq!(
            reported, expected,
            "the reported base class must match the LOCALAPPDATA/USERPROFILE relation"
        );
    }
    #[cfg(unix)]
    {
        let _ = base;
        assert!(
            reported,
            "POSIX protection does not depend on the base location"
        );
    }
}

#[test]
fn unsupported_storage_claim_is_refused() {
    let sandbox = unique_dir("claim");
    let _ = R32HostAuthority::open_test_sandbox(&sandbox).expect("baseline record");
    let path = sandbox.join(R32_HOST_AUTHORITY_LEAF);
    let mut record = read_record(&sandbox);
    // A metadata-only record that claims something other than memory-only
    // storage is not a form this product writes; it must not be accepted.
    record["version"] = json!(R32_HOST_AUTHORITY_VERSION_METADATA_ONLY);
    record["secret_storage"] = json!("on_disk_plaintext");
    if let Some(object) = record.as_object_mut() {
        object.remove("secret_hex");
    }
    std::fs::write(&path, record.to_string()).expect("tampered record written");
    let refusal = R32HostAuthority::open_test_sandbox(&sandbox)
        .expect_err("an unknown storage claim must be refused");
    assert!(
        refusal.to_string().contains("memory_only"),
        "the refusal must name the only accepted storage form: {refusal}"
    );
}
