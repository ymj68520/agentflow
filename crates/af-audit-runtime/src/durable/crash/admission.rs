//! P34-A controlled child crash admission (spec §3).
//!
//! Admission is an explicit, machine-readable gate. Only
//! `CRASH_CHILD_SANDBOX_ADMITTED` permits a real controlled child
//! termination; `PARTIAL` and `BLOCKED` keep every experiment at model level.
//! The checks are read-only or create only the dedicated run sandbox, and no
//! process is spawned or signalled by admission.

use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::fs;
use std::path::{Path, PathBuf};

/// The three admission verdicts (spec §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashAdmissionVerdict {
    /// All safety preconditions hold; controlled termination is authorized.
    Admitted,
    /// Non-blocking evidence gaps exist; real termination stays disabled.
    Partial,
    /// A safety precondition failed; no child termination may run.
    Blocked,
}

impl CrashAdmissionVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admitted => "CRASH_CHILD_SANDBOX_ADMITTED",
            Self::Partial => "CRASH_CHILD_SANDBOX_PARTIAL",
            Self::Blocked => "CRASH_CHILD_SANDBOX_BLOCKED",
        }
    }
}

/// One admission check with its machine-readable result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashAdmissionCheck {
    /// Stable check name.
    pub name: &'static str,
    /// Whether the check passed.
    pub passed: bool,
    /// Observed detail or the blocking diagnostic code.
    pub detail: String,
}

/// The full P34-A admission record.
#[derive(Debug, Clone)]
pub struct CrashExperimentAdmission {
    /// Final verdict.
    pub verdict: CrashAdmissionVerdict,
    /// Every check in evaluation order.
    pub checks: Vec<CrashAdmissionCheck>,
    /// Canonical sandbox root for the run.
    pub sandbox_root: Option<PathBuf>,
    /// Canonical dedicated child executable.
    pub executable: Option<PathBuf>,
    /// Blocking diagnostic, if any.
    pub diagnostic: Option<LCR>,
}

impl CrashExperimentAdmission {
    /// Whether real controlled termination is permitted.
    #[must_use]
    pub const fn termination_allowed(&self) -> bool {
        matches!(self.verdict, CrashAdmissionVerdict::Admitted)
    }
}

fn check(name: &'static str, passed: bool, detail: impl Into<String>) -> CrashAdmissionCheck {
    CrashAdmissionCheck {
        name,
        passed,
        detail: detail.into(),
    }
}

/// Evaluates admission for one run. `sandbox_base` is the per-run directory
/// (typically `target/p34-local-crash/<run-id>`); `executable` is the
/// supervisor-validated dedicated child binary.
#[must_use]
pub fn evaluate_crash_admission(
    run_id: &str,
    sandbox_base: &Path,
    executable: &Path,
    max_rounds: usize,
) -> CrashExperimentAdmission {
    let mut checks = Vec::new();
    let mut partial = false;
    let mut blocked: Option<LCR> = None;
    let block = |code: LCR| Some(code);

    // 1. Platform: controlled termination support is Linux-only.
    let platform_ok = cfg!(target_os = "linux");
    checks.push(check(
        "platform_linux",
        platform_ok,
        if platform_ok {
            "linux Child::kill lifecycle available"
        } else {
            "LCR-005"
        },
    ));
    if !platform_ok {
        blocked = block(LCR::CrashPlatformUnsupported);
    }

    // 2. Run identity shape and reuse check.
    let run_id_ok = !run_id.is_empty()
        && run_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        && run_id.len() <= 64;
    checks.push(check(
        "run_identity_shape",
        run_id_ok,
        if run_id_ok {
            "bounded token"
        } else {
            "LCR-007"
        },
    ));
    if !run_id_ok {
        blocked = block(LCR::ChildIdentityNotVerified);
    }

    // 3. Sandbox root: create (or canonicalize) under the experiment area.
    let canonical_root = if let Ok(path) =
        fs::create_dir_all(sandbox_base).and_then(|()| fs::canonicalize(sandbox_base))
    {
        Some(path)
    } else {
        checks.push(check("sandbox_root", false, "LCR-001"));
        blocked = block(LCR::CrashSandboxRootNotApproved);
        None
    };
    if let Some(root) = &canonical_root {
        let is_dir = root.is_dir();
        checks.push(check("sandbox_root", is_dir, root.display().to_string()));
        if !is_dir {
            blocked = block(LCR::CrashSandboxRootNotApproved);
        }
        // A non-empty pre-existing run directory is identity reuse.
        let non_empty = fs::read_dir(root).is_ok_and(|mut iter| iter.next().is_some());
        if non_empty {
            checks.push(check("run_identity_unused", false, "LCR-004"));
            blocked = block(LCR::CrashRunIdentityReused);
        } else {
            checks.push(check("run_identity_unused", true, "fresh run directory"));
        }
        // /proc must exist for the cooperative PID liveness hint.
        let proc_ok = Path::new("/proc").is_dir();
        checks.push(check(
            "proc_available",
            proc_ok,
            if proc_ok { "/proc mounted" } else { "LCR-006" },
        ));
        if !proc_ok {
            blocked = block(LCR::CrashAdmissionBlocked);
        }
    }

    // 4. Same filesystem as the workspace (rename premise).
    if let Some(root) = &canonical_root {
        // Device identity is a Linux premise. On Windows safe std exposes no
        // volume id, so the premise stays unproven and this admission fails
        // closed instead of claiming a shared filesystem.
        let same_fs = fs::metadata(root)
            .and_then(|root_meta| {
                fs::metadata(env!("CARGO_MANIFEST_DIR")).map(|ws_meta| {
                    crate::platform::same_filesystem(&root_meta, &ws_meta).unwrap_or(false)
                })
            })
            .unwrap_or(false);
        checks.push(check(
            "same_filesystem",
            same_fs,
            if same_fs {
                "sandbox and workspace share one device"
            } else {
                "LCR-001"
            },
        ));
        if !same_fs {
            blocked = block(LCR::CrashSandboxRootNotApproved);
        }
    }

    // 5. Dedicated child executable identity.
    let canonical_exe = match fs::canonicalize(executable) {
        Ok(path) if path.is_file() => Some(path),
        _ => {
            checks.push(check("child_executable", false, "LCR-003"));
            blocked = block(LCR::CrashChildExecutableUnknown);
            None
        }
    };
    if let Some(exe) = &canonical_exe {
        let name_ok = exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "p34-crash-child" || name.starts_with("p34-crash-child"));
        let under_target = exe
            .components()
            .any(|component| component.as_os_str() == "target");
        let passes = name_ok && under_target;
        checks.push(check(
            "child_executable",
            passes,
            if passes {
                exe.display().to_string()
            } else {
                "LCR-003".to_string()
            },
        ));
        if !passes {
            blocked = block(LCR::CrashChildExecutableUnknown);
        }
    }

    // 6. Resource budgets never exceed the P33 caps; round cap is 64.
    let budgets_ok = super::MAX_CRASH_SANDBOX_BYTES <= super::P33_SANDBOX_BYTES_CAP
        && super::MAX_CRASH_FILES <= super::P33_FILE_CAP
        && super::MAX_CRASH_TRANSACTIONS <= super::P33_TRANSACTION_CAP
        && max_rounds <= super::MAX_CRASH_ROUNDS;
    checks.push(check(
        "resource_budgets",
        budgets_ok,
        if budgets_ok {
            "within P33 caps; rounds <= 64"
        } else {
            "LCR-002"
        },
    ));
    if !budgets_ok {
        blocked = block(LCR::CrashSandboxBudgetExceeded);
    }

    // 7. Soft evidence: the experiment area must stay under the owned target
    //    tree. A canonical root outside `target/` degrades to PARTIAL (and is
    //    independently blocked by the same-filesystem check in practice).
    if let Some(root) = &canonical_root {
        let under_target = root
            .components()
            .any(|component| component.as_os_str() == "target");
        if under_target {
            checks.push(check("experiment_area_owned", true, "under target/"));
        } else {
            checks.push(check("experiment_area_owned", false, "outside target/"));
            partial = true;
        }
    }

    let verdict = if blocked.is_some() {
        CrashAdmissionVerdict::Blocked
    } else if partial {
        CrashAdmissionVerdict::Partial
    } else {
        CrashAdmissionVerdict::Admitted
    };

    CrashExperimentAdmission {
        verdict,
        checks,
        sandbox_root: canonical_root,
        executable: canonical_exe,
        diagnostic: blocked,
    }
}
