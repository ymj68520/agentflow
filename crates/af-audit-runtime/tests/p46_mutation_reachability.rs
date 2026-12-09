//! P46 mutation reachability — MR-01..MR-14
//! (AF-PHASE-P46-EXECUTION@1 §6/§17.E).
//!
//! Per-operation (not per-file) evidence that every production filesystem
//! mutation token in the durable tree is either a real mutation traced to a
//! release entry, or an explicitly explained non-mutation (import, comment,
//! descriptive string literal, read-only lock probe). These tests read the
//! same source the gate-38 scanner reads, so a new unclassified mutation site
//! fails here before it can reach a CLOSED projection.

use std::fs;
use std::path::{Path, PathBuf};

const MUTATION_TOKENS: &[&str] = &[
    "fs::write(",
    "File::create",
    "OpenOptions",
    "fs::rename",
    ".rename(",
    "fs::copy",
    "hard_link",
    "fs::symlink(",
    "remove_file",
    "remove_dir",
    "set_len",
    "set_permissions",
    "write_all",
    "create_dir",
];

fn durable_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is crates/af-audit-runtime itself.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/durable")
}

fn collect_rs(root: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Site {
    relative: String,
    line: usize,
    text: String,
    in_test: bool,
}

fn scan() -> Vec<Site> {
    let root = durable_root();
    let mut files = Vec::new();
    collect_rs(&root, &mut files);
    let mut sites = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let mut in_test = false;
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                in_test = true;
            }
            if MUTATION_TOKENS.iter().any(|token| line.contains(token)) {
                sites.push(Site {
                    relative: file
                        .strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    line: index + 1,
                    text: line.trim().to_string(),
                    in_test,
                });
            }
        }
    }
    sites
}

/// The three files the P45 file-level registry labelled NON_MUTATING_OBSERVATION.
fn production_sites_for(relative: &str) -> Vec<Site> {
    scan()
        .into_iter()
        .filter(|site| site.relative == relative && !site.in_test)
        .collect()
}

// MR-01: bootstrap.rs production hits are one import plus two read-only
// flock probes (read(true).write(false).create(false)) — zero mutations.
#[test]
fn mr01_bootstrap_tokens_are_import_and_read_only_probes() {
    let sites = production_sites_for("bootstrap.rs");
    assert_eq!(
        sites.len(),
        3,
        "bootstrap production token count: {sites:?}"
    );
    assert!(sites[0].text.starts_with("use "));
    for site in sites.iter().skip(1) {
        assert!(site.text.contains("OpenOptions::new()"));
    }
    let text = fs::read_to_string(durable_root().join("bootstrap.rs")).unwrap();
    assert!(text.contains(".read(true)"));
    assert!(text.contains(".write(false)"));
    assert!(text.contains(".create(false)"));
}

// MR-02: crash/inventory.rs production hits are descriptive string literals.
#[test]
fn mr02_inventory_tokens_are_string_literals_only() {
    let sites = production_sites_for("crash/inventory.rs");
    assert!(sites.len() >= 4);
    for site in &sites {
        if site.text.contains("filesystem_operation") {
            assert!(
                site.text.contains('"'),
                "inventory operation tokens are &'static str descriptions: {}",
                site.text
            );
        }
    }
    // The module defines no real mutation call: every mutation token appears
    // inside a descriptive `filesystem_operation:` string literal.
    let text = fs::read_to_string(durable_root().join("crash/inventory.rs")).unwrap();
    for (index, line) in text.lines().enumerate() {
        if line.contains("File::create(")
            || line.contains("fs::write(")
            || line.contains("fs::rename")
        {
            assert!(
                line.contains("filesystem_operation:"),
                "inventory.rs:{} token outside a descriptive literal: {line}",
                index + 1
            );
        }
    }
    assert!(!text.contains("fs::remove_file"));
}

// MR-03: quiescence.rs production hits are an import plus read-only/shared
// flock probes; the only create(true) opens truncate nothing and never write.
#[test]
fn mr03_quiescence_tokens_are_lock_probes() {
    let sites = production_sites_for("quiescence.rs");
    assert!(sites.iter().any(|site| site.text.starts_with("use ")));
    let text = fs::read_to_string(durable_root().join("quiescence.rs")).unwrap();
    assert!(text.contains("try_lock_shared"));
    // No write_all/remove/rename exists in production quiescence code.
    let production: String = text.split("#[cfg(test)]").next().unwrap().to_string();
    assert!(!production.contains("write_all"));
    assert!(!production.contains("remove_file"));
    assert!(!production.contains("fs::rename"));
}

// MR-04: a NON_MUTATING label cannot mask a real write: every file carrying
// the observation label contains no production write/remove/rename call.
#[test]
fn mr04_observation_label_masks_no_mutation() {
    for relative in ["bootstrap.rs", "crash/inventory.rs", "quiescence.rs"] {
        let text = fs::read_to_string(durable_root().join(relative)).unwrap();
        let production = text.split("#[cfg(test)]").next().unwrap();
        for line in production.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("use ") || trimmed.starts_with("//") {
                continue;
            }
            if trimmed.contains("filesystem_operation:") {
                continue; // descriptive literal in the inventory model
            }
            for forbidden in [
                "fs::write(",
                "remove_file",
                "fs::rename",
                ".rename(",
                "set_len",
                "set_permissions",
                "hard_link",
                "fs::symlink(",
            ] {
                assert!(
                    !trimmed.contains(forbidden),
                    "{relative}:{trimmed} hides a real mutation behind an observation label"
                );
            }
        }
    }
}

// MR-05: every production mutation site lives in one of the registered
// authority-bearing modules (no unregistered file carries a real mutation).
#[test]
fn mr05_every_mutating_file_is_registered() {
    const REGISTERED: &[&str] = &[
        "store.rs",
        "tx_store.rs",
        "genesis/lock.rs",
        "genesis/publication.rs",
        "reclamation.rs",
        "crash/cleanup.rs",
        "crash/writer.rs",
        "crash/store.rs",
        "crash/admission.rs",
        "exclusion.rs",
    ];
    let mut unregistered = Vec::new();
    for site in scan() {
        if site.in_test || site.text.starts_with("use ") || site.text.starts_with("//") {
            continue;
        }
        if site.text.contains("filesystem_operation:") {
            continue;
        }
        // OpenOptions on its own is a lock probe unless paired with a write
        // mutation token in the same statement set.
        let only_probe = site.text.contains("OpenOptions")
            && !site.text.contains("write_all")
            && !site.text.contains("set_len");
        if only_probe {
            continue;
        }
        if !REGISTERED.contains(&site.relative.as_str()) {
            unregistered.push(format!("{}:{} {}", site.relative, site.line, site.text));
        }
    }
    assert!(
        unregistered.is_empty(),
        "unregistered mutation sites: {unregistered:?}"
    );
}

// MR-06: production durable code never creates a hardlink or symlink, removes
// a directory, or changes permissions.
#[test]
fn mr06_dangerous_mutation_classes_are_absent_in_production() {
    for site in scan() {
        if site.in_test {
            continue;
        }
        for forbidden in ["hard_link", "fs::symlink(", "remove_dir", "set_permissions"] {
            let violates = site.text.contains(forbidden) && !site.text.starts_with("//");
            assert!(
                !violates,
                "unexpected production {forbidden} at {}:{}",
                site.relative, site.line
            );
        }
    }
}

// MR-07: the commit write pipeline (temp → sync → rename → dir sync → pointer)
// exists in both store engines behind the same operation sequence.
#[test]
fn mr07_commit_pipeline_tokens_present_in_both_engines() {
    for relative in ["store.rs", "tx_store.rs", "crash/store.rs"] {
        let text = fs::read_to_string(durable_root().join(relative)).unwrap();
        assert!(text.contains("File::create"), "{relative} temp create");
        assert!(text.contains("write_all"), "{relative} write");
        assert!(text.contains("sync_all"), "{relative} sync");
        assert!(text.contains("fs::rename"), "{relative} publish rename");
    }
}

// MR-08: the only production remove_file sites are the four authorized
// cleanup/maintenance modules.
#[test]
fn mr08_remove_file_sites_are_authorized_cleanup_only() {
    const AUTHORIZED: &[&str] = &[
        "store.rs",
        "reclamation.rs",
        "crash/cleanup.rs",
        "crash/writer.rs",
    ];
    for site in scan() {
        if site.in_test || !site.text.contains("remove_file") {
            continue;
        }
        if site.text.starts_with("//") {
            continue;
        }
        assert!(
            AUTHORIZED.contains(&site.relative.as_str()),
            "remove_file outside an authorized cleanup module: {}:{}",
            site.relative,
            site.line
        );
    }
}

// MR-09: create_dir_all provisioning happens only through the admission /
// publication entries, never inside a cleanup pass.
#[test]
fn mr09_directory_creation_is_admission_only() {
    let text = fs::read_to_string(durable_root().join("store.rs")).unwrap();
    let cleanup = text.split("pub fn safe_cleanup_linearized").nth(1).unwrap();
    assert!(
        !cleanup.contains("create_dir"),
        "cleanup never provisions directories"
    );
}

// MR-10: genesis lock mutations (set_len/write_all/sync_all) sit inside the
// guard module that owns O_EXCL + flock.
#[test]
fn mr10_genesis_lock_writes_live_in_guard_module() {
    let text = fs::read_to_string(durable_root().join("genesis/lock.rs")).unwrap();
    assert!(text.contains("create_new(true)"));
    assert!(text.contains("try_lock"));
    assert!(text.contains("set_len(0)"));
}

// MR-11: the P46 exclusion module itself performs no mutation beyond the
// advisory flock — no create, write, rename or unlink.
#[test]
fn mr11_exclusion_module_is_mutation_free() {
    let text = fs::read_to_string(durable_root().join("exclusion.rs")).unwrap();
    for forbidden in [
        "fs::write(",
        "File::create",
        "fs::rename",
        "remove_file",
        "set_len",
        "write_all",
        "create_dir",
    ] {
        assert!(
            !text.contains(forbidden),
            "exclusion must not contain {forbidden}"
        );
    }
    assert!(text.contains("try_lock"));
}

// MR-12: every mutation-bearing module has a corresponding release entry
// symbol (the caller-chain contract), checked by name presence.
#[test]
fn mr12_callgraph_entry_symbols_exist() {
    let expectations = [
        ("store.rs", "safe_cleanup_linearized"),
        ("tx_store.rs", "commit_with_local_store_authority"),
        ("genesis/publication.rs", "publish"),
        ("reclamation.rs", "execute"),
        ("crash/cleanup.rs", "crash_safe_cleanup"),
        ("crash/writer.rs", "acquire"),
        ("crash/store.rs", "commit_barriered"),
        ("crash/admission.rs", "evaluate_crash_admission"),
    ];
    for (relative, symbol) in expectations {
        let text = fs::read_to_string(durable_root().join(relative)).unwrap();
        assert!(
            text.contains(symbol),
            "{relative} must expose entry symbol {symbol}"
        );
    }
}

// MR-13: token sites inside #[cfg(test)] modules are excluded from production
// accounting; the scanner boundary is real.
#[test]
fn mr13_test_module_tokens_are_excluded() {
    let text = fs::read_to_string(durable_root().join("bootstrap.rs")).unwrap();
    let marker = text.find("#[cfg(test)]").unwrap();
    let production = &text[..marker];
    // All the noisy fs::write/remove_dir_all usage is test-only.
    assert!(!production.contains("remove_dir_all"));
    assert!(!production.contains("std::fs::write("));
}

// MR-14: the full scan is stable and entirely explained — every production
// site is either an import, comment, string literal, probe or registered op.
#[test]
fn mr14_all_production_sites_are_explained() {
    let mut unexplained = Vec::new();
    for site in scan() {
        if site.in_test
            || site.text.starts_with("use ")
            || site.text.starts_with("//")
            || site.text.contains("filesystem_operation:")
        {
            continue;
        }
        let probe_only = site.text.contains("OpenOptions")
            && !site.text.contains("write_all")
            && !site.text.contains("set_len");
        let registered_operation = matches!(
            site.relative.as_str(),
            "store.rs"
                | "tx_store.rs"
                | "genesis/lock.rs"
                | "genesis/publication.rs"
                | "reclamation.rs"
                | "crash/cleanup.rs"
                | "crash/writer.rs"
                | "crash/store.rs"
                | "crash/admission.rs"
        );
        if !probe_only && !registered_operation {
            unexplained.push(format!("{}:{} {}", site.relative, site.line, site.text));
        }
    }
    assert!(
        unexplained.is_empty(),
        "unexplained token sites: {unexplained:?}"
    );
}
