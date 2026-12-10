//! AF-WIN-B04 (round AF-WIN-05-CLOSURE): explicit platform capability
//! admission for durable execution authority.
//!
//! # Why this module exists
//!
//! The AF-WIN-05A round blocked Windows durable execution from a single
//! observation: [`crate::platform::require_directory_durability`] could not
//! open a directory as a file object, so the commit sequence's directory sync
//! was unsatisfiable. That inference is *true but not sufficient*: it makes the
//! whole durable story rest on one probe, and it says nothing about object
//! identity, volume identity, ownership, ACL protection or atomic publication.
//! A reviewer could not tell from the code which premises the durable contract
//! actually needs, and a platform that happened to open directories would have
//! been admitted even though it lacks owner and volume authority.
//!
//! This module replaces that inference with a declared contract:
//!
//! * every platform facility the durable commit contract depends on is named in
//!   [`Capability`];
//! * the running platform's support for each facility is declared once, in
//!   [`declarations`], with the measurement that justifies it;
//! * [`require_durable_execution_admission`] refuses unless **every** required
//!   capability is [`Support::Available`], and reports exactly which are not;
//! * a weaker-but-present facility ([`Support::Surrogate`]) never satisfies the
//!   contract, because a durable write authority is an *execution* authority
//!   and the round's rule is that a weak identity may not sign one;
//! * [`Support::Unverified`] fails closed exactly like [`Support::Absent`], so
//!   "we did not measure it" can never be read as "it works".
//!
//! Nothing here probes the filesystem, allocates, or performs I/O at call time:
//! the answer is a property of the compiled target, which is what makes it a
//! contract rather than a sample. The operating-system probes stay available as
//! separate evidence ([`crate::platform::directory_sync_probe`] and the
//! AF-WIN-05A probe suite) but no longer *are* the admission decision.
//!
//! # What this module deliberately does not do
//!
//! It does not grant authority on Linux by measuring: it declares that Linux
//! supplies every facility, and the pre-existing durable tests remain the
//! evidence that the declaration is true in practice. It does not add an error
//! variant to any frozen family: callers map the refusal onto the family code
//! they already own (`KLV-006` for the writer lock, `GNV-003` for genesis), so
//! the diagnosis contract of both families is unchanged.
//!
//! It also does not pretend that a volatile (non-durable) execution needs any of
//! this: [`require_durable_execution_admission`] is called only by code paths
//! that would otherwise mint durable authority, and the volatile paths keep
//! working on a platform that fails every row.

use std::fmt;

/// A platform facility the durable commit contract depends on.
///
/// The list is deliberately closed: adding a capability means changing the
/// admission contract, which is a reviewed decision rather than an incidental
/// edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// A file object can be named reliably enough to revalidate it (the
    /// `(device, inode)` analogue).
    FileObjectIdentity,
    /// Two objects can be proven to live on one filesystem.
    VolumeIdentity,
    /// The owner of a file or directory can be read and enforced.
    OwnerAcl,
    /// A secret-bearing file can be made unreadable to other principals.
    PrivateFileProtection,
    /// An exclusive advisory or mandatory lock can be taken on a file.
    NativeFileLock,
    /// A completed file can be published with all-or-nothing visibility.
    AtomicFilePublication,
    /// A directory entry can be flushed so a rename survives a crash.
    DirectoryDurability,
    /// A foreign process can be identified beyond its numeric id.
    ProcessIdentity,
    /// A terminated process's outcome is authoritative (not merely a code).
    ExitAuthority,
}

impl Capability {
    /// Every capability, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::FileObjectIdentity,
        Self::VolumeIdentity,
        Self::OwnerAcl,
        Self::PrivateFileProtection,
        Self::NativeFileLock,
        Self::AtomicFilePublication,
        Self::DirectoryDurability,
        Self::ProcessIdentity,
        Self::ExitAuthority,
    ];

    /// Stable identifier used in evidence and refusal text.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::FileObjectIdentity => "file_object_identity",
            Self::VolumeIdentity => "volume_identity",
            Self::OwnerAcl => "owner_acl",
            Self::PrivateFileProtection => "private_file_protection",
            Self::NativeFileLock => "native_file_lock",
            Self::AtomicFilePublication => "atomic_file_publication",
            Self::DirectoryDurability => "directory_durability",
            Self::ProcessIdentity => "process_identity",
            Self::ExitAuthority => "exit_authority",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// How well the running platform supplies one [`Capability`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Support {
    /// The facility exists and is strong enough to carry a durable contract.
    Available,
    /// The facility exists in a weaker form that is useful for diagnostics but
    /// must never sign an execution authority.
    Surrogate,
    /// The facility does not exist on this platform.
    Absent,
    /// The facility was not measured, so its absence cannot be excluded.
    Unverified,
}

impl Support {
    /// Stable identifier used in evidence and refusal text.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Surrogate => "surrogate",
            Self::Absent => "absent",
            Self::Unverified => "unverified",
        }
    }

    /// Whether this state satisfies the durable contract.
    ///
    /// Only [`Self::Available`] does. A surrogate is exactly the case the round
    /// had to rule on — Windows can reconstruct a *plausible* object identity —
    /// and the ruling is that plausibility is not authority.
    #[must_use]
    pub const fn satisfies_durable_authority(self) -> bool {
        matches!(self, Self::Available)
    }
}

impl fmt::Display for Support {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// One row of the platform capability table.
#[derive(Debug, Clone, Copy)]
pub struct Declaration {
    /// The facility being declared.
    pub capability: Capability,
    /// The declared support level.
    pub support: Support,
    /// The measurement or specification section that justifies the level.
    pub evidence: &'static str,
}

/// Identifier of the platform this build declares capabilities for.
#[cfg(unix)]
pub const PLATFORM_ID: &str = "unix-posix";

/// Identifier of the platform this build declares capabilities for.
#[cfg(windows)]
pub const PLATFORM_ID: &str = "windows-x86_64-msvc";

/// The declared capability table for this target.
///
/// Linux is unchanged by this round: every facility the durable contract needs
/// is a POSIX facility the existing AF-B01..B21 evidence already exercises
/// (`lstat` identity, `st_dev`, `flock`, `fsync` on a directory descriptor,
/// `rename`, mode bits, `wait`/signal status), so all rows are
/// [`Support::Available`] and no Linux behaviour changes.
///
/// Windows rows are the *measured* results of the AF-WIN-05A probe suite plus
/// the AF-WIN-05-CLOSURE re-checks; each row names what was measured so a
/// reviewer can re-run the probe instead of trusting this table.
#[cfg(unix)]
pub const PLATFORM_CAPABILITIES: &[Declaration] = &[
    Declaration {
        capability: Capability::FileObjectIdentity,
        support: Support::Available,
        evidence: "lstat (st_dev, st_ino); exercised by p35/p41/p45 identity suites",
    },
    Declaration {
        capability: Capability::VolumeIdentity,
        support: Support::Available,
        evidence: "st_dev comparison; platform::same_filesystem returns Some(device_equal)",
    },
    Declaration {
        capability: Capability::OwnerAcl,
        support: Support::Available,
        evidence: "st_uid/st_gid plus mode bits; exercised by p47/p48 authority suites",
    },
    Declaration {
        capability: Capability::PrivateFileProtection,
        support: Support::Available,
        evidence: "PermissionExt mode 0o600 on private files; exercised by sandbox suites",
    },
    Declaration {
        capability: Capability::NativeFileLock,
        support: Support::Available,
        evidence: "File::try_lock exclusive/shared; p35/p38/p41 lock suites",
    },
    Declaration {
        capability: Capability::AtomicFilePublication,
        support: Support::Available,
        evidence: "rename(2) within one directory; genesis publication suite",
    },
    Declaration {
        capability: Capability::DirectoryDurability,
        support: Support::Available,
        evidence: "File::open(dir) + sync_all; durable::store::sync_dir commit sequence",
    },
    Declaration {
        capability: Capability::ProcessIdentity,
        support: Support::Available,
        evidence: "pid plus /proc-visible start identity in the supervisor suites",
    },
    Declaration {
        capability: Capability::ExitAuthority,
        support: Support::Available,
        evidence: "ExitStatusExt::signal plus wait status; crash/supervisor suites",
    },
];

/// The declared capability table for this target.
///
/// See the `unix` variant for the Linux side. Every Windows row below is a
/// measurement, not an expectation; the AF-WIN-05-CLOSURE probe report carries
/// the raw operating-system answers.
#[cfg(windows)]
pub const PLATFORM_CAPABILITIES: &[Declaration] = &[
    Declaration {
        capability: Capability::FileObjectIdentity,
        support: Support::Surrogate,
        evidence: "creation_time + attributes only; file_index/volume_serial_number unstable (E0658); \
                   NTFS name tunnelling keeps creation_time across delete-and-recreate",
    },
    Declaration {
        capability: Capability::VolumeIdentity,
        support: Support::Absent,
        evidence: "no stable volume serial through safe std; platform::same_filesystem returns None",
    },
    Declaration {
        capability: Capability::OwnerAcl,
        support: Support::Absent,
        evidence: "no owner or DACL read/write through safe std; AR-02A (crates/af-platform-win) now reads and \
                   verifies the owner and DACL for private-material checking, but durable owner control and \
                   owner-generation fencing remain AR-02B",
    },
    Declaration {
        capability: Capability::PrivateFileProtection,
        support: Support::Surrogate,
        evidence: "AR-02A: crates/af-platform-win creates private files and directories with a protected DACL \
                   (current user, S-1-5-18, S-1-5-32-544) at creation time and re-verifies it by handle. \
                   Surrogate rather than Available: no object identity, no owner control, no durability, so this \
                   still does not satisfy durable authority",
    },
    Declaration {
        capability: Capability::NativeFileLock,
        support: Support::Available,
        evidence: "File::try_lock (LockFileEx) measured exclusive across processes",
    },
    Declaration {
        capability: Capability::AtomicFilePublication,
        support: Support::Surrogate,
        evidence: "rename-over-existing measured inside one directory; no handle-relative replace, \
                   no proof the rename is durable",
    },
    Declaration {
        capability: Capability::DirectoryDurability,
        support: Support::Absent,
        evidence: "File::open(directory) refused (errno 13), so directory fsync is unreachable",
    },
    Declaration {
        capability: Capability::ProcessIdentity,
        support: Support::Surrogate,
        evidence: "process id plus open handle, no creation-time revalidation of a foreign process",
    },
    Declaration {
        capability: Capability::ExitAuthority,
        support: Support::Surrogate,
        evidence: "exit code only; TerminateProcess reports no signal, so exit status is not \
                   authoritative for abnormal termination",
    },
];

/// Why durable execution authority was refused.
///
/// The refusal carries every unsatisfied capability with its declared state, so
/// a caller can log a precise reason and a reviewer can see that the decision
/// came from the contract rather than from one failed system call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableAdmissionDenied {
    /// Platform identifier whose table produced the refusal.
    pub platform: &'static str,
    /// Every capability that does not satisfy [`Support::satisfies_durable_authority`].
    pub missing: Vec<(Capability, Support)>,
}

impl DurableAdmissionDenied {
    /// The unsatisfied capabilities, in declaration order.
    #[must_use]
    pub fn missing_capabilities(&self) -> Vec<Capability> {
        self.missing.iter().map(|(capability, _)| *capability).collect()
    }

    /// A stable, machine-readable summary: `capability:state` pairs.
    #[must_use]
    pub fn summary(&self) -> String {
        self.missing
            .iter()
            .map(|(capability, support)| format!("{}:{}", capability.id(), support.id()))
            .collect::<Vec<_>>()
            .join(",")
    }
}

impl fmt::Display for DurableAdmissionDenied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "durable_execution_admission_denied: platform={} missing={}",
            self.platform,
            self.summary()
        )
    }
}

impl std::error::Error for DurableAdmissionDenied {}

/// The declared table for this target, as a slice.
#[must_use]
pub fn declarations() -> &'static [Declaration] {
    PLATFORM_CAPABILITIES
}

/// The declared support level of one capability on this target.
///
/// A capability that is missing from the table is [`Support::Unverified`]: an
/// incomplete table must fail closed, never open.
#[must_use]
pub fn support_of(capability: Capability) -> Support {
    PLATFORM_CAPABILITIES
        .iter()
        .find(|row| row.capability == capability)
        .map_or(Support::Unverified, |row| row.support)
}

/// The evidence string declared for one capability, if any.
#[must_use]
pub fn evidence_of(capability: Capability) -> Option<&'static str> {
    PLATFORM_CAPABILITIES
        .iter()
        .find(|row| row.capability == capability)
        .map(|row| row.evidence)
}

/// Whether this target can ever carry a durable execution authority.
#[must_use]
pub fn durable_authority_possible() -> bool {
    Capability::ALL
        .iter()
        .all(|capability| support_of(*capability).satisfies_durable_authority())
}

/// Every capability that does not satisfy the durable contract, in declaration
/// order. Empty means the contract is satisfiable on this target.
#[must_use]
pub fn unsatisfied_capabilities() -> Vec<(Capability, Support)> {
    Capability::ALL
        .iter()
        .map(|capability| (*capability, support_of(*capability)))
        .filter(|(_, support)| !support.satisfies_durable_authority())
        .collect()
}

/// The admission gate for every code path that would otherwise mint durable
/// write or execution authority.
///
/// Call this *before* creating a lock object, writing a store file, or issuing
/// any token that a business handler could act on. A refusal means:
///
/// * no authority is issued;
/// * no durable object is created, so a later run cannot mistake a half-built
///   store for an admitted one;
/// * no business handler runs.
///
/// The check is a table lookup: it cannot be satisfied by a directory that
/// happens to be openable, and it cannot be defeated by a filesystem that
/// reports plausible metadata.
///
/// # Errors
/// [`DurableAdmissionDenied`] listing every unsatisfied capability.
pub fn require_durable_execution_admission() -> Result<(), DurableAdmissionDenied> {
    let missing = unsatisfied_capabilities();
    if missing.is_empty() {
        return Ok(());
    }
    Err(DurableAdmissionDenied {
        platform: PLATFORM_ID,
        missing,
    })
}

/// The capability report as stable `key=value` lines, for evidence capture.
///
/// Format, one line per capability, then one summary line:
///
/// ```text
/// capability=<id> support=<id> satisfies=<true|false> evidence=<text>
/// platform=<id> durable_authority_possible=<true|false>
/// ```
#[must_use]
pub fn describe() -> String {
    let mut out = String::new();
    for row in PLATFORM_CAPABILITIES {
        out.push_str("capability=");
        out.push_str(row.capability.id());
        out.push_str(" support=");
        out.push_str(row.support.id());
        out.push_str(" satisfies=");
        out.push_str(if row.support.satisfies_durable_authority() {
            "true"
        } else {
            "false"
        });
        out.push_str(" evidence=");
        out.push_str(row.evidence);
        out.push('\n');
    }
    out.push_str("platform=");
    out.push_str(PLATFORM_ID);
    out.push_str(" durable_authority_possible=");
    out.push_str(if durable_authority_possible() {
        "true"
    } else {
        "false"
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_covers_every_capability_exactly_once() {
        for capability in Capability::ALL {
            let hits = PLATFORM_CAPABILITIES
                .iter()
                .filter(|row| row.capability == capability)
                .count();
            assert_eq!(hits, 1, "{} must appear exactly once", capability.id());
        }
        assert_eq!(PLATFORM_CAPABILITIES.len(), Capability::ALL.len());
    }

    #[test]
    fn every_declaration_carries_evidence() {
        for row in PLATFORM_CAPABILITIES {
            assert!(
                !row.evidence.trim().is_empty(),
                "{} has no evidence",
                row.capability.id()
            );
        }
    }

    #[test]
    fn only_available_satisfies_and_nothing_else_does() {
        assert!(Support::Available.satisfies_durable_authority());
        assert!(!Support::Surrogate.satisfies_durable_authority());
        assert!(!Support::Absent.satisfies_durable_authority());
        assert!(!Support::Unverified.satisfies_durable_authority());
    }

    #[test]
    fn support_of_reads_the_declared_row() {
        for row in PLATFORM_CAPABILITIES {
            assert_eq!(support_of(row.capability), row.support);
            assert_eq!(evidence_of(row.capability), Some(row.evidence));
        }
    }

    #[test]
    fn refusal_lists_only_unsatisfied_rows() {
        match require_durable_execution_admission() {
            Ok(()) => {
                assert!(durable_authority_possible());
                assert!(unsatisfied_capabilities().is_empty());
            }
            Err(denied) => {
                assert!(!durable_authority_possible());
                assert!(!denied.missing.is_empty());
                for (capability, support) in &denied.missing {
                    assert!(!support.satisfies_durable_authority());
                    assert!(denied.summary().contains(capability.id()));
                }
            }
        }
    }

    #[test]
    fn describe_emits_one_line_per_capability() {
        let text = describe();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), Capability::ALL.len() + 1);
        assert!(lines[lines.len() - 1].starts_with("platform="));
    }
}
