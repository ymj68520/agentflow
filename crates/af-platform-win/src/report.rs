//! What a successful private-material call actually proved.
//!
//! A report is evidence, so it records the *observed* rule rather than the *intended*
//! one. If the observed rule is not the declared rule the call fails and no report is
//! produced, so a report that exists is itself the statement "the read-back matched the
//! declaration".

use std::path::PathBuf;

/// The kind of object a report describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    /// A regular file.
    File,
    /// A directory whose children inherit the declared rule.
    Directory,
}

impl ObjectKind {
    /// Stable identifier used in evidence documents.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
        }
    }
}

/// Why a principal is admitted to the declared rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantRole {
    /// The user the current process runs as: the operator who owns the data.
    CurrentUser,
    /// `NT AUTHORITY\SYSTEM`: operating-system maintenance.
    System,
    /// `BUILTIN\Administrators`: recovery of the operator's own data root.
    Administrators,
    /// The POSIX file owner, on the unix backend.
    FilesystemOwner,
}

impl GrantRole {
    /// Stable identifier used in evidence documents.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CurrentUser => "current_user",
            Self::System => "system",
            Self::Administrators => "administrators",
            Self::FilesystemOwner => "filesystem_owner",
        }
    }
}

/// One observed access grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    principal: String,
    role: GrantRole,
    mask: u32,
    inheritable: bool,
}

impl Grant {
    pub(crate) fn new(
        principal: impl Into<String>,
        role: GrantRole,
        mask: u32,
        inheritable: bool,
    ) -> Self {
        Self {
            principal: principal.into(),
            role,
            mask,
            inheritable,
        }
    }

    /// The principal, as a SID string on Windows or a symbolic owner name on POSIX.
    #[must_use]
    pub fn principal(&self) -> &str {
        &self.principal
    }

    /// Why this principal is admitted.
    #[must_use]
    pub fn role(&self) -> GrantRole {
        self.role
    }

    /// The observed access mask.
    #[must_use]
    pub fn mask(&self) -> u32 {
        self.mask
    }

    /// Whether the grant is inherited by children created later.
    #[must_use]
    pub fn inheritable(&self) -> bool {
        self.inheritable
    }
}

/// The verified state of one private object.
#[derive(Clone, Debug)]
pub struct Report {
    kind: ObjectKind,
    backend: &'static str,
    contract: &'static str,
    path: PathBuf,
    owner: String,
    inheritance_protected: bool,
    grants: Vec<Grant>,
    bytes: u64,
    observed_mode: Option<u32>,
}

impl Report {
    pub(crate) fn new(
        kind: ObjectKind,
        backend: &'static str,
        contract: &'static str,
        path: PathBuf,
        owner: String,
        inheritance_protected: bool,
        grants: Vec<Grant>,
        bytes: u64,
        observed_mode: Option<u32>,
    ) -> Self {
        Self {
            kind,
            backend,
            contract,
            path,
            owner,
            inheritance_protected,
            grants,
            bytes,
            observed_mode,
        }
    }

    /// Record the observed size once the caller has queried it.
    ///
    /// Only the Windows backend has to fill this in after creation (it queries the size
    /// through the handle); the POSIX backend knows the size from the metadata directly.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn set_bytes(&mut self, bytes: u64) {
        self.bytes = bytes;
    }

    /// The kind of object.
    #[must_use]
    pub fn kind(&self) -> ObjectKind {
        self.kind
    }

    /// The backend that proved it.
    #[must_use]
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// The contract that was enforced.
    #[must_use]
    pub fn contract_id(&self) -> &'static str {
        self.contract
    }

    /// The object the report is about.
    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The observed owner, as a SID string on Windows.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Whether the DACL is marked protected, so parent inheritance cannot widen it.
    ///
    /// On the POSIX backend this is `true` when the mode grants nothing to group or
    /// other, which is the equivalent statement for that mechanism.
    #[must_use]
    pub fn inheritance_protected(&self) -> bool {
        self.inheritance_protected
    }

    /// The observed grants, in the order the platform reported them.
    #[must_use]
    pub fn grants(&self) -> &[Grant] {
        &self.grants
    }

    /// Observed size in bytes, or `0` for a directory.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The observed POSIX mode, when the unix backend produced this report.
    #[must_use]
    pub fn observed_mode(&self) -> Option<u32> {
        self.observed_mode
    }

    /// The principals that hold access, as a sorted list of stable identifiers.
    ///
    /// Evidence documents compare this list between two runs; it is derived from the
    /// observed grants, never from the declaration.
    #[must_use]
    pub fn principal_list(&self) -> Vec<String> {
        let mut principals: Vec<String> = self
            .grants
            .iter()
            .map(|grant| grant.principal().to_string())
            .collect();
        principals.sort();
        principals
    }

    /// A one-line stable rendering, used in evidence documents and log lines.
    #[must_use]
    pub fn summary(&self) -> String {
        let grants = self
            .grants
            .iter()
            .map(|grant| {
                format!(
                    "{}:{}:0x{:08x}{}",
                    grant.principal(),
                    grant.role().as_str(),
                    grant.mask(),
                    if grant.inheritable() { ":inheritable" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{} {} owner={} protected={} grants=[{}]",
            self.backend,
            self.kind.as_str(),
            self.owner,
            self.inheritance_protected,
            grants
        )
    }
}
