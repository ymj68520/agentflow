//! Typed failures of the private-material adapter.
//!
//! The caller has to be able to tell *why* an object was refused, because the product
//! reacts differently to "this rule is weaker than declared" (possible disclosure, do
//! not read the secret) and "this platform call failed" (transient or environmental).
//! Nothing here is collapsed into a single opaque string, and nothing is downgraded to
//! a warning: the caller either has a verified object or an error.

use std::path::{Path, PathBuf};

/// A private-material operation that did not establish or confirm the declared rule.
#[derive(Debug)]
#[non_exhaustive]
pub enum PrivateMaterialError {
    /// An operating-system file operation failed.
    Io {
        /// The adapter operation that failed.
        operation: &'static str,
        /// The object being operated on.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// A Win32 call returned a failure code.
    ///
    /// The numeric code is preserved so the operator sees the exact reason instead of a
    /// paraphrase; `code` is the value `GetLastError` reported for the failing call.
    Platform {
        /// The Win32 call that failed.
        operation: &'static str,
        /// The object being operated on.
        path: PathBuf,
        /// The `GetLastError` value of the failing call.
        code: u32,
    },
    /// The object exists but its access rule is not the declared private rule.
    ///
    /// `offending` names every principal that holds access without being declared. It is
    /// the disclosure-relevant failure: the product must not read a secret through an
    /// object in this state.
    NotPrivate {
        /// The object that failed verification.
        path: PathBuf,
        /// What was expected, in a form an operator can act on.
        expected: String,
        /// What the object actually carries.
        observed: String,
        /// Principals holding access without being declared, formatted as SIDs or modes.
        offending: Vec<String>,
    },
    /// The object is not the kind the caller asked for, or cannot be safely inspected.
    UnsupportedObject {
        /// The object that was refused.
        path: PathBuf,
        /// Why it was refused.
        detail: String,
    },
    /// The object's owner is not an admitted principal.
    OwnerNotAdmitted {
        /// The object that was refused.
        path: PathBuf,
        /// The owner as observed.
        owner: String,
        /// The admitted owner set, in a form an operator can act on.
        admitted: Vec<String>,
    },
    /// The object is larger than the caller is willing to read.
    SizeExceeded {
        /// The object that was refused.
        path: PathBuf,
        /// The observed size.
        bytes: u64,
        /// The caller's bound.
        max_bytes: u64,
    },
    /// The object already exists, so this call cannot claim it created the rule.
    AlreadyExists {
        /// The object that already exists.
        path: PathBuf,
    },
    /// The declared rule could not even be built for this process.
    ///
    /// For example the process token does not yield a user SID, or the constructed ACL
    /// would exceed its declared size. This is a hard stop: without the rule there is
    /// nothing to install and nowhere to fall back to.
    ContractUnavailable {
        /// What could not be established.
        detail: String,
    },
}

impl PrivateMaterialError {
    /// Build an [`PrivateMaterialError::Io`].
    pub(crate) fn io(operation: &'static str, path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_path_buf(),
            source,
        }
    }

    /// Build a [`PrivateMaterialError::Platform`].
    ///
    /// Only the Windows backend produces this variant; the POSIX backend reports through
    /// [`PrivateMaterialError::Io`], so the constructor is unused there by construction.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn platform(operation: &'static str, path: &Path, code: u32) -> Self {
        Self::Platform {
            operation,
            path: path.to_path_buf(),
            code,
        }
    }

    /// Build a [`PrivateMaterialError::UnsupportedObject`].
    pub(crate) fn unsupported(path: &Path, detail: impl Into<String>) -> Self {
        Self::UnsupportedObject {
            path: path.to_path_buf(),
            detail: detail.into(),
        }
    }

    /// Build a [`PrivateMaterialError::ContractUnavailable`].
    ///
    /// Only the Windows backend can lose the declared rule (a token without a user SID, a
    /// malformed well-known SID, an ACL that cannot be sized); POSIX has no equivalent.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn contract(detail: impl Into<String>) -> Self {
        Self::ContractUnavailable {
            detail: detail.into(),
        }
    }

    /// Stable machine-readable classification, recorded in evidence documents.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Io { .. } => "io",
            Self::Platform { .. } => "platform",
            Self::NotPrivate { .. } => "not_private",
            Self::UnsupportedObject { .. } => "unsupported_object",
            Self::OwnerNotAdmitted { .. } => "owner_not_admitted",
            Self::SizeExceeded { .. } => "size_exceeded",
            Self::AlreadyExists { .. } => "already_exists",
            Self::ContractUnavailable { .. } => "contract_unavailable",
        }
    }

    /// Whether the failure means "the object may already be disclosed".
    ///
    /// A caller that is about to read a secret uses this to distinguish a possible
    /// disclosure from an environmental failure, and refuses to read in both cases but
    /// reports them differently.
    #[must_use]
    pub fn is_disclosure_risk(&self) -> bool {
        matches!(self, Self::NotPrivate { .. } | Self::OwnerNotAdmitted { .. })
    }
}

impl std::fmt::Display for PrivateMaterialError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "{operation} failed for {}: {source}",
                path.display()
            ),
            Self::Platform {
                operation,
                path,
                code,
            } => write!(
                formatter,
                "{operation} failed for {} with Win32 error {code}: {}",
                path.display(),
                win32_message(*code)
            ),
            Self::NotPrivate {
                path,
                expected,
                observed,
                offending,
            } => write!(
                formatter,
                "{} is not private: expected {expected}, observed {observed}, undeclared access held by [{}]",
                path.display(),
                offending.join(", ")
            ),
            Self::UnsupportedObject { path, detail } => {
                write!(formatter, "{} was refused: {detail}", path.display())
            }
            Self::OwnerNotAdmitted {
                path,
                owner,
                admitted,
            } => write!(
                formatter,
                "{} is owned by {owner}, which is not in the admitted owner set [{}]",
                path.display(),
                admitted.join(", ")
            ),
            Self::SizeExceeded {
                path,
                bytes,
                max_bytes,
            } => write!(
                formatter,
                "{} is {bytes} bytes, above the {max_bytes}-byte bound",
                path.display()
            ),
            Self::AlreadyExists { path } => {
                write!(formatter, "{} already exists", path.display())
            }
            Self::ContractUnavailable { detail } => {
                write!(formatter, "the private-material contract is unavailable: {detail}")
            }
        }
    }
}

impl std::error::Error for PrivateMaterialError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Human-readable text for the Win32 codes this adapter can actually produce.
///
/// Deliberately a small table rather than a full `FormatMessage` call: `FormatMessage`
/// allocates and its lifetime rules would add unsafe surface for no diagnostic gain.
fn win32_message(code: u32) -> &'static str {
    match code {
        5 => "access denied",
        6 => "invalid handle",
        87 => "invalid parameter",
        122 => "buffer too small",
        123 => "invalid name",
        1307 => "this security identifier cannot be assigned as the owner of this object",
        1314 => "a required privilege is not held by the client",
        1332 => "no mapping between account names and security identifiers was done",
        1337 => "the security identifier structure is invalid",
        1338 => "the security descriptor structure is invalid",
        _ => "see the Win32 reference for this code",
    }
}
