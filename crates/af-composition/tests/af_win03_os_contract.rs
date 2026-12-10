//! AF-WIN-03: Windows base-OS capability contract.
//!
//! These tests assert the *observed* behaviour of the exact primitives the
//! installed product depends on: path containment, Unicode/space/long paths,
//! case folding, canonical byte stability, staged publication, the kernel file
//! lock, and the single-host launch authority. They run on a real filesystem
//! inside a per-test synthetic sandbox and never touch user data.
//!
//! Cases that are genuinely platform-specific state their platform contract
//! explicitly per `cfg`, so the file stays honest on Linux instead of being
//! silently skipped: a Windows-only limitation is asserted as a limitation
//! (the test fails if the platform ever improves), never papered over.
//!
//! Selection rationale: every assertion below corresponds to a mechanism the
//! product actually executes — `af_composition::install_lock` for the single
//! host authority, `af_composition::durable_codec` for canonical bytes, and
//! `std`'s publication primitives that `af-launch`/`durable_takeover` use.

use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

fn sandbox(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "af-win03-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("sandbox root");
    fs::canonicalize(&root).expect("canonical sandbox root")
}

fn sha256_hex(bytes: &[u8]) -> String {
    af_composition::durable_codec::encode_lower_hex(&af_durability::journal::internal_sha2(bytes))
}

// ---------------------------------------------------------------- paths ----

#[test]
fn path_containment_is_component_wise_not_string_prefix() {
    let root = sandbox("containment");
    let child = root.join("child");
    let sibling_text = format!("{}2", root.to_string_lossy());
    let sibling = Path::new(&sibling_text);

    assert!(child.starts_with(&root), "a real child is contained");
    assert!(
        !sibling.starts_with(&root),
        "a sibling whose *string* begins with the root is not contained"
    );
    assert!(
        sibling
            .to_string_lossy()
            .starts_with(&root.to_string_lossy().into_owned()),
        "the naive string-prefix predicate the product must never use would wrongly accept the sibling"
    );

    let escaped = root.join("..").join("outside");
    assert!(
        !escaped
            .canonicalize()
            .map(|resolved| resolved.starts_with(&root))
            .unwrap_or(false),
        "a `..` escape resolves outside the root"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn paths_with_spaces_unicode_and_relative_segments_round_trip() {
    let root = sandbox("unicode");
    let nested = root.join("中文 目录").join("任务 文件.json");
    fs::create_dir_all(nested.parent().expect("parent")).expect("unicode dirs");
    let mut file = File::create(&nested).expect("unicode file create");
    file.write_all("{\"任务\":\"检查\",\"值\":\"路径 带空格\"}".as_bytes())
        .expect("unicode write");
    file.sync_all().expect("unicode sync");
    drop(file);

    let read_back = fs::read_to_string(&nested).expect("unicode read");
    assert_eq!(
        read_back, "{\"任务\":\"检查\",\"值\":\"路径 带空格\"}",
        "UTF-8 JSON with Chinese content survives the filesystem unchanged"
    );
    let joined = root.join("中文 目录").join(".").join("任务 文件.json");
    assert_eq!(
        fs::read_to_string(&joined).expect("dot segment read"),
        read_back,
        "a `.` segment does not disturb resolution"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn long_path_is_writable_at_244_characters() {
    let root = sandbox("longpath");
    let mut deep = root.clone();
    for index in 0..6 {
        deep.push(format!("segment{index:02}"));
    }
    fs::create_dir_all(&deep).expect("deep dirs");
    let file = deep.join(format!("{}.json", "x".repeat(120)));
    let length = file.to_string_lossy().len();
    fs::write(&file, b"long").expect("long path write");
    assert_eq!(fs::read_to_string(&file).expect("long path read"), "long");
    assert!(length >= 200, "the exercised path is genuinely long: {length}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case_variants_resolve_to_one_file_and_one_identity() {
    let root = sandbox("casefold");
    let upper = root.join("Case.TXT");
    let lower = root.join("case.txt");
    fs::write(&upper, b"case").expect("upper write");
    assert_eq!(
        fs::read_to_string(&lower).expect("lower alias read"),
        "case",
        "Windows resolves the case variant to the same file"
    );
    let a = fs::metadata(&upper).expect("upper metadata");
    let b = fs::metadata(&lower).expect("lower metadata");
    assert_eq!(
        af_audit_runtime::platform::MetadataExt::ino(&a),
        af_audit_runtime::platform::MetadataExt::ino(&b),
        "the identity surrogate is per object, not per spelling"
    );
    let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn windows_name_normalisation_depends_on_the_path_form() {
    // Non-verbatim (legacy Win32) paths strip trailing dots, so `x.` and `x`
    // alias and the second write lands on the first name. The installed
    // product canonicalises every root, and a canonicalised Windows path
    // carries the `\\?\` verbatim prefix, which disables that normalisation —
    // so the packager must refuse such names anyway to stay portable, and the
    // product never relies on stripping.
    let plain = std::env::temp_dir().join(format!("af-win03-plain-{}", std::process::id()));
    let _ = fs::remove_dir_all(&plain);
    fs::create_dir_all(&plain).expect("plain root");
    fs::write(plain.join("aliased"), b"base").expect("plain base");
    fs::write(plain.join("aliased."), b"stripped").expect("plain dotted write");
    let plain_read = fs::read_to_string(plain.join("aliased")).expect("plain read");
    assert_eq!(
        plain_read, "stripped",
        "a legacy path strips the trailing dot and aliases the base name"
    );

    let verbatim = fs::canonicalize(&plain).expect("canonical root");
    let form = verbatim.to_string_lossy().into_owned();
    assert!(
        form.starts_with(r"\\?\"),
        "a canonicalised Windows path is verbatim, which is the form the product uses: {form}"
    );
    fs::write(verbatim.join("literal"), b"base").expect("verbatim base");
    fs::write(verbatim.join("literal."), b"literal").expect("verbatim dotted write");
    assert_eq!(
        fs::read_to_string(verbatim.join("literal.")).expect("verbatim dotted read"),
        "literal",
        "under the verbatim prefix the dotted name is literal and does not alias"
    );
    assert_eq!(
        fs::read_to_string(verbatim.join("literal")).expect("verbatim base read"),
        "base",
        "the base name keeps its own bytes"
    );

    // Alternate data streams remain an aliasing class in both forms.
    fs::write(verbatim.join("colon:ads"), b"stream").expect("ads write");
    assert!(
        verbatim.join("colon").is_file(),
        "`name:stream` is stored under the base name; the packager must refuse `:`"
    );

    // Reserved DOS device names are observed, not assumed: whatever the host
    // does with them, the packager refuses them so the package stays portable
    // (the packaging audit asserts that refusal in AF-WIN-05).
    let device = verbatim.join("CON");
    let device_opened = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&device)
        .is_ok();
    println!("reserved_name_CON_opened={device_opened} appears={}", device.exists());

    let _ = fs::remove_dir_all(&plain);
}

// ------------------------------------------------------------ encoding ----

#[test]
fn canonical_bytes_are_not_rewritten_by_the_platform() {
    let root = sandbox("encoding");
    let lf = "{\n\"任务\":\"a\\\\b\",\n\"值\":\"空格 与 反斜杠 \\\\ \"\n}\n";
    let crlf = lf.replace('\n', "\r\n");
    let lf_path = root.join("lf.json");
    let crlf_path = root.join("crlf.json");
    fs::write(&lf_path, lf.as_bytes()).expect("lf write");
    fs::write(&crlf_path, crlf.as_bytes()).expect("crlf write");

    assert_eq!(
        fs::read(&lf_path).expect("lf read"),
        lf.as_bytes(),
        "LF bytes are preserved byte for byte on Windows"
    );
    assert_eq!(
        fs::read(&crlf_path).expect("crlf read"),
        crlf.as_bytes(),
        "CRLF bytes are preserved byte for byte on Windows"
    );
    assert_ne!(
        sha256_hex(lf.as_bytes()),
        sha256_hex(crlf.as_bytes()),
        "the frozen digest is byte-exact and does not normalise newlines"
    );

    let parsed_lf: Value = serde_json::from_str(lf).expect("lf json");
    let parsed_crlf: Value = serde_json::from_str(&crlf).expect("crlf json");
    assert_eq!(parsed_lf, parsed_crlf, "both newline forms decode equally");

    // The product's own canonical value codec: exact bytes must be stable and
    // must not depend on host newline or Unicode normalisation behaviour.
    let value = af_core::value::Value::List(vec![
        af_core::value::Value::String("中文 任务".to_owned()),
        af_core::value::Value::String("a\\b\t".to_owned()),
        af_core::value::Value::UInt64(7),
    ]);
    let encoded = af_composition::durable_codec::encode_value(&value).expect("canonical encode");
    let decoded = af_composition::durable_codec::decode_value(&encoded).expect("canonical decode");
    assert_eq!(decoded, value, "canonical encode/decode round trip");
    let reencoded = af_composition::durable_codec::encode_value(&decoded).expect("re-encode");
    assert_eq!(
        encoded, reencoded,
        "canonical codec bytes are byte-identical on re-encode"
    );

    let composed = af_core::value::Value::String("é".to_owned());
    let decomposed = af_core::value::Value::String("e\u{301}".to_owned());
    let composed_bytes =
        af_composition::durable_codec::encode_value(&composed).expect("composed");
    let decomposed_bytes =
        af_composition::durable_codec::encode_value(&decomposed).expect("decomposed");
    assert_ne!(
        composed_bytes, decomposed_bytes,
        "the R31 value codec transports text verbatim: it performs no host-dependent \
         Unicode normalisation, so the same input bytes yield the same output bytes on \
         every platform"
    );
    let _ = fs::remove_dir_all(&root);
}

// --------------------------------------------------------- publication ----

#[test]
fn create_new_refuses_an_existing_target_without_clobbering() {
    let root = sandbox("createnew");
    let target = root.join("snapshot.json");
    fs::write(&target, b"original").expect("original");
    let error = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .expect_err("create_new must refuse an existing object");
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read_to_string(&target).expect("read"),
        "original",
        "the refused create left the original bytes untouched"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn staged_rename_publishes_over_an_existing_target_and_leaves_no_staging_file() {
    let root = sandbox("publication");
    let target = root.join("state.json");
    let staging = root.join("state.staging");
    fs::write(&target, b"old").expect("old state");
    let mut file = File::create(&staging).expect("staging create");
    file.write_all(b"new")
        .and_then(|()| file.sync_all())
        .expect("staging write+sync");
    drop(file);
    fs::rename(&staging, &target).expect("publish by rename");
    assert_eq!(
        fs::read_to_string(&target).expect("read published"),
        "new",
        "the rename replaced the target atomically enough for the reader"
    );
    assert!(
        !staging.exists(),
        "the staging file is consumed by the publication"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn failed_write_keeps_the_previous_valid_state() {
    let root = sandbox("failedwrite");
    let target = root.join("state.json");
    fs::write(&target, b"committed").expect("committed state");
    let mut permissions = fs::metadata(&target).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&target, permissions).expect("set readonly");

    let denied = OpenOptions::new().write(true).open(&target).is_err();
    assert!(
        denied,
        "the write-open of a protected object is refused instead of silently accepted"
    );
    assert_eq!(
        fs::read_to_string(&target).expect("read after refusal"),
        "committed",
        "the refused write left the committed fact intact"
    );

    let mut restore = fs::metadata(&target).expect("metadata").permissions();
    restore.set_readonly(false);
    fs::set_permissions(&target, restore).expect("restore writable");
    let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn windows_directory_sync_is_unavailable_which_is_a_durability_gap() {
    let root = sandbox("dirsync");
    // Linux opens a directory and fsyncs it; Windows std cannot obtain a
    // directory handle at all, so the "directory entry is durable" step has no
    // Windows equivalent. Recorded as a durable prerequisite gap.
    let opened = File::open(&root);
    match opened {
        Err(error) => {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::PermissionDenied,
                "the observed Windows failure is PermissionDenied: {error:?}"
            );
        }
        Ok(handle) => {
            // If a future toolchain exposes directory handles, syncing must
            // still fail loudly rather than appear to succeed.
            assert!(
                handle.sync_all().is_err(),
                "directory sync must not claim success"
            );
        }
    }
    let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn a_held_read_handle_does_not_block_replace_on_windows() {
    let root = sandbox("renameopen");
    let target = root.join("live.json");
    fs::write(&target, b"first").expect("first");
    let held = File::open(&target).expect("held open");
    let replacement = root.join("live.next");
    fs::write(&replacement, b"second").expect("replacement");
    fs::rename(&replacement, &target).expect("replace while open");
    drop(held);
    assert_eq!(
        fs::read_to_string(&target).expect("read"),
        "second",
        "std opens with FILE_SHARE_DELETE, so replacement succeeds while a reader is open"
    );
    let _ = fs::remove_dir_all(&root);
}

// --------------------------------------------------------------- locks ----

#[test]
fn kernel_file_lock_excludes_a_second_handle_and_recovers_on_close() {
    let root = sandbox("filelock");
    let path = root.join("writer.lock");
    let first = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .expect("first open");
    first.try_lock().expect("first exclusive lock");

    let second = OpenOptions::new()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&path)
        .expect("second open");
    match second.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {}
        other => panic!("the second exclusive lock must be refused, got {other:?}"),
    }

    drop(first);
    second
        .try_lock()
        .expect("the lock is released when the holder closes");
    drop(second);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn single_host_authority_is_exclusive_and_recovers_after_release() {
    let root = sandbox("hostlock");
    let mut first = af_composition::install_lock::acquire_authority(&root).expect("first authority");
    assert_eq!(first.previous_generation(), 0, "a fresh host has no generation");
    first
        .initialize(1, "af-win03-test", &root)
        .expect("initialize generation 1");

    match af_composition::install_lock::acquire_authority(&root) {
        Err(af_composition::install_lock::LaunchLockRefusal::Contended) => {}
        other => panic!("a second live authority must be refused, got {other:?}"),
    }

    first.release().expect("formal release");
    let second =
        af_composition::install_lock::acquire_authority(&root).expect("authority after release");
    assert_eq!(
        second.previous_generation(),
        1,
        "the released record is retained so generations keep increasing"
    );
    drop(second);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_supervising_record_without_exit_evidence_is_never_taken_over() {
    let root = sandbox("takeover");
    let host = root.join("host");
    fs::create_dir_all(&host).expect("host dir");
    let record = json!({
        "schema": af_composition::install_lock::HOST_LOCK_SCHEMA,
        "label": "af-win03-crafted",
        "phase": "supervising",
        "owner_id": "0".repeat(32),
        "generation": 7,
        "data_root": root.to_string_lossy(),
        "launcher_pid": 4242,
        "launcher_starttime": 9_000_000,
        "bridge_pid": 4243,
        "bridge_starttime": 9_000_001,
        "started_at_ms": 1_700_000_000_000u64,
    });
    fs::write(host.join("host.lock"), record.to_string()).expect("crafted lock record");

    // Windows cannot re-prove a foreign process identity, so a record that
    // claims a supervising bridge must stay refused. Linux resolves the exact
    // `/proc` identity, so dead pids there make the same record legitimately
    // recoverable; the two platforms are asserted separately instead of one
    // expectation being bent to fit both.
    let outcome = af_composition::install_lock::acquire_authority(&host);
    #[cfg(windows)]
    match outcome {
        Err(af_composition::install_lock::LaunchLockRefusal::UnprovenExit(detail)) => {
            assert!(
                !detail.is_empty(),
                "the refusal explains why the previous host exit is unproven"
            );
        }
        other => panic!("a supervising record must never be silently taken over, got {other:?}"),
    }
    #[cfg(unix)]
    match outcome {
        Ok(lock) => {
            assert_eq!(
                lock.previous_generation(),
                7,
                "Linux proves the recorded processes absent, so recovery keeps the generation"
            );
            drop(lock);
        }
        other => panic!("Linux should resolve the recorded dead pids, got {other:?}"),
    }
    let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn windows_identity_surrogate_is_defeated_by_ntfs_name_tunnelling() {
    let root = sandbox("tunneling");
    let path = root.join("generation.json");
    fs::write(&path, b"origin").expect("origin");
    use af_audit_runtime::platform::MetadataExt;
    let original = fs::metadata(&path).expect("metadata");
    let original_identity = (original.dev(), original.ino());

    // Inside the NTFS tunnelling window a delete+recreate of the same name is
    // handed the previous creation timestamp, so the surrogate cannot tell the
    // two objects apart. This is the documented Windows weakness: it is
    // asserted, not hidden.
    fs::remove_file(&path).expect("remove");
    fs::write(&path, b"origin").expect("recreate");
    let recreated = fs::metadata(&path).expect("metadata");
    assert_eq!(
        (recreated.dev(), recreated.ino()),
        original_identity,
        "within the tunnelling window the surrogate reports the same identity"
    );

    // Outside the window the timestamps differ, so replacement is detectable.
    fs::remove_file(&path).expect("remove again");
    std::thread::sleep(std::time::Duration::from_secs(16));
    fs::write(&path, b"origin").expect("recreate after window");
    let after_window = fs::metadata(&path).expect("metadata");
    assert_ne!(
        (after_window.dev(), after_window.ino()),
        original_identity,
        "beyond the tunnelling window a recreated object gets a new identity"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn same_filesystem_answer_is_never_fabricated() {
    let root = sandbox("samefs");
    let a = fs::metadata(&root).expect("root metadata");
    let b = fs::metadata(std::env::temp_dir()).expect("temp metadata");
    let answer = af_audit_runtime::platform::same_filesystem(&a, &b);
    #[cfg(windows)]
    assert!(
        answer.is_none(),
        "Windows must answer None: no volume identity is available in safe std"
    );
    #[cfg(unix)]
    assert!(
        answer.is_some(),
        "Linux answers from the device id"
    );
    let _ = fs::remove_dir_all(&root);
}
