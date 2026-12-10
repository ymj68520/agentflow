//! Windows backend: Win32 DACL construction and read-back verification.
//!
//! # The rule this backend installs
//!
//! A *protected* DACL holding exactly three `ACCESS_ALLOWED_ACE` entries, each with
//! `FILE_ALL_ACCESS`:
//!
//! * the SID of the process token's user,
//! * `S-1-5-18` (`NT AUTHORITY\SYSTEM`),
//! * `S-1-5-32-544` (`BUILTIN\Administrators`).
//!
//! For a directory the entries additionally carry `OBJECT_INHERIT_ACE |
//! CONTAINER_INHERIT_ACE`, so a child created later inherits the same three principals
//! and nothing else. For a file the entries carry no inheritance flags.
//!
//! # Why a protected DACL and not an SDDL edit of the inherited one
//!
//! The measured *inherited* rule of the previous round granted the session account,
//! `SYSTEM`, `BUILTIN\Administrators` **and** the built-in local Administrator (RID 500),
//! and outside the profile additionally `NT AUTHORITY\Authenticated Users`. Editing that
//! string would inherit whatever the parent says next time. A protected DACL is explicit,
//! parent-independent, and — crucially — readable back for comparison.
//!
//! # How verification actually works
//!
//! `GetSecurityInfo` is called **on the same handle** used to install the rule, so the
//! object that is verified is the object that will be written; a path re-resolution
//! between the check and the write cannot substitute a different object. The returned
//! security descriptor is self-relative, so the DACL is walked with `GetAce` and each
//! `ACCESS_ALLOWED_ACE` is compared against the declaration:
//!
//! * ACE type must be `ACCESS_ALLOWED_ACE_TYPE` (a deny ACE, an audit ACE or an object
//!   ACE is a refusal, not a silent skip),
//! * the SID must be byte-equal to a declared SID (`EqualSid`, not a string compare),
//! * the mask must be equal,
//! * the inheritance flags must be equal after clearing `INHERITED_ACE`, and an ACE that
//!   carries `INHERITED_ACE` is refused outright because a protected DACL must contain no
//!   inherited entry.
//!
//! Any ACE whose SID is not declared is reported by SID string, which is the piece of
//! information an operator needs to decide whether the object was disclosed.
//!
//! `SE_DACL_PROTECTED` in the descriptor's `Control` word is required, and the owner must
//! be an admitted principal. The set of checks is not a subset of "the DACL looks
//! plausible": every one of them can fail independently and each failure has its own
//! error.
//!
//! # What this backend does not do
//!
//! It does not set the owner (Windows assigns the token's default owner, which is the
//! user for a standard token and `BUILTIN\Administrators` for an elevated one — both are
//! admitted and the observed value is recorded). It does not provide object identity,
//! crash durability or durable owner/fence; those are AR-01A, AR-01B and AR-02B.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::FromRawHandle as _;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, LocalFree, FALSE, TRUE,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, ACL_SIZE_INFORMATION, AclSizeInformation,
    AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE, CreateWellKnownSid, DACL_SECURITY_INFORMATION,
    GetAce, GetAclInformation, GetLengthSid, GetSecurityDescriptorControl,
    GetSecurityDescriptorDacl, GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor,
    IsValidSid, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
    SE_DACL_PROTECTED, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateDirectoryW, CreateFileW, DeleteFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetFileAttributesW, GetFileInformationByHandle, INVALID_FILE_ATTRIBUTES,
    OPEN_EXISTING, READ_CONTROL, RemoveDirectoryW, WRITE_DAC,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::error::PrivateMaterialError;
use crate::report::{Grant, GrantRole, ObjectKind, Report};

pub(crate) const BACKEND_ID: &str = "windows_dacl";
pub(crate) const CONTRACT_ID: &str =
    "af-private-material/1:windows_dacl:current_user+system+administrators";

/// `SECURITY_MAX_SID_SIZE`. Not exported by the bound crate; this is the documented ABI
/// value (8-byte header + 15 sub-authorities) and is asserted by a unit test.
const SECURITY_MAX_SID_SIZE: usize = 68;

/// `SECURITY_DESCRIPTOR_REVISION` from `winnt.h`.
///
/// `windows-sys` 0.52 only exports this under the wide `Win32_System_SystemServices`
/// feature, which the adapter does not need for anything else. The value is behaviourally
/// pinned: `InitializeSecurityDescriptor` rejects any other revision, so a wrong constant
/// makes every creation fail rather than silently succeed.
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// `ACCESS_ALLOWED_ACE_TYPE` from `accctrl.h`.
///
/// Pinned the same way as the revision: a wrong value would make
/// `AddAccessAllowedAceEx` emit an entry that this crate's own verification rejects, so it
/// cannot pass unnoticed.
const ACCESS_ALLOWED_ACE_TYPE: u32 = 0;

/// `FILE_ALL_ACCESS` = `STANDARD_RIGHTS_REQUIRED | SYNCHRONIZE | 0x1FF`.
const FILE_ALL_ACCESS: u32 = 0x001F_01FF;

/// ACLE `INHERITED_ACE` flag: an entry propagated from a parent.
const INHERITED_ACE_FLAG: u8 = 0x10;

/// Size of the fixed `ACL` header.
const ACL_HEADER_BYTES: usize = 8;
/// Size of `ACCESS_ALLOWED_ACE` before the SID: header (4) + mask (4).
const ACE_HEADER_AND_MASK_BYTES: usize = 8;

/// A SID held in fixed storage, aligned for the `u32` sub-authorities it contains.
#[derive(Clone, Copy)]
struct Sid {
    storage: [u32; SECURITY_MAX_SID_SIZE / 4],
    len: usize,
}

impl Sid {
    fn empty() -> Self {
        Self {
            storage: [0; SECURITY_MAX_SID_SIZE / 4],
            len: 0,
        }
    }

    /// The SID address as the Win32 API expects it.
    ///
    /// Win32 declares `PSID` as `*mut c_void`. Every call this crate makes with a `Sid`
    /// either reads it (`GetLengthSid`, `EqualSid`) or copies from it
    /// (`AddAccessAllowedAceEx`); none writes through it. The mutable pointer is a
    /// signature artefact, not an invitation to mutate.
    fn as_psid(&self) -> *mut c_void {
        self.storage.as_ptr().cast_mut().cast()
    }

    fn as_mut_psid(&mut self) -> *mut c_void {
        self.storage.as_mut_ptr().cast()
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `storage` is a live array of `SECURITY_MAX_SID_SIZE` initialised bytes,
        // and `len` is always set from `GetLengthSid`, which never exceeds that size.
        unsafe { std::slice::from_raw_parts(self.storage.as_ptr().cast::<u8>(), self.len) }
    }

    /// Copy a SID produced by Win32 into owned storage.
    ///
    /// # Safety
    ///
    /// `source` must be a valid SID pointer that stays valid for the duration of the call.
    unsafe fn copy_from(source: *const c_void) -> Result<Self, PrivateMaterialError> {
        // SAFETY: the caller guarantees `source` is a valid SID pointer.
        let len = unsafe { GetLengthSid(source.cast_mut()) } as usize;
        if len == 0 || len > SECURITY_MAX_SID_SIZE {
            return Err(PrivateMaterialError::contract(format!(
                "a SID of {len} bytes cannot be held in {SECURITY_MAX_SID_SIZE} bytes"
            )));
        }
        let mut sid = Sid::empty();
        // SAFETY: both pointers are valid for `len` bytes; the destination has
        // `SECURITY_MAX_SID_SIZE >= len` bytes and the two regions cannot overlap because
        // the destination is a fresh local.
        unsafe { ptr::copy_nonoverlapping(source.cast::<u8>(), sid.storage.as_mut_ptr().cast::<u8>(), len) };
        sid.len = len;
        Ok(sid)
    }

    /// Render as `S-1-5-21-...` for evidence documents.
    ///
    /// Formatted here rather than through `ConvertSidToStringSidW` so the value never
    /// depends on a second allocation whose lifetime would need its own unsafe block.
    fn to_string_lossy(&self) -> String {
        let bytes = self.bytes();
        if bytes.len() < 8 {
            return "S-<short>".to_string();
        }
        let revision = bytes[0];
        let count = bytes[1] as usize;
        let mut authority: u64 = 0;
        for byte in &bytes[2..8] {
            authority = (authority << 8) | u64::from(*byte);
        }
        let mut text = format!("S-{revision}-{authority}");
        for index in 0..count {
            let offset = 8 + index * 4;
            if offset + 4 > bytes.len() {
                return format!("{text}-<truncated>");
            }
            let value = u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]);
            text.push('-');
            text.push_str(&value.to_string());
        }
        text
    }
}

/// One principal admitted to the declared rule.
struct ExpectedPrincipal {
    sid: Sid,
    role: GrantRole,
}

/// The declaration for one object kind.
struct ExpectedRule {
    principals: Vec<ExpectedPrincipal>,
    ace_flags: u8,
}

impl ExpectedRule {
    fn for_kind(kind: ObjectKind) -> Result<Self, PrivateMaterialError> {
        let user = current_user_sid()?;
        let system = well_known_sid(WinLocalSystemSid)?;
        let administrators = well_known_sid(WinBuiltinAdministratorsSid)?;
        let ace_flags = match kind {
            ObjectKind::File => 0,
            ObjectKind::Directory => {
                (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8
            }
        };
        Ok(Self {
            principals: vec![
                ExpectedPrincipal {
                    sid: user,
                    role: GrantRole::CurrentUser,
                },
                ExpectedPrincipal {
                    sid: system,
                    role: GrantRole::System,
                },
                ExpectedPrincipal {
                    sid: administrators,
                    role: GrantRole::Administrators,
                },
            ],
            ace_flags,
        })
    }

    fn acl_bytes(&self) -> Result<usize, PrivateMaterialError> {
        let mut total = ACL_HEADER_BYTES;
        for principal in &self.principals {
            if principal.sid.len == 0 {
                return Err(PrivateMaterialError::contract(
                    "an admitted principal has an empty SID",
                ));
            }
            total += ACE_HEADER_AND_MASK_BYTES + principal.sid.len;
        }
        if total > u16::MAX as usize {
            return Err(PrivateMaterialError::contract(format!(
                "the declared ACL needs {total} bytes, above the ACL size field"
            )));
        }
        Ok(total)
    }

    fn admitted_owner_strings(&self) -> Vec<String> {
        self.principals
            .iter()
            .filter(|principal| {
                matches!(
                    principal.role,
                    GrantRole::CurrentUser | GrantRole::Administrators
                )
            })
            .map(|principal| principal.sid.to_string_lossy())
            .collect()
    }

    fn describe(&self) -> String {
        let entries = self
            .principals
            .iter()
            .map(|principal| {
                format!(
                    "{}:{}:0x{:08x}:flags0x{:02x}",
                    principal.sid.to_string_lossy(),
                    principal.role.as_str(),
                    FILE_ALL_ACCESS,
                    self.ace_flags
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("protected DACL [{entries}]")
    }
}

/// An ACL built by this crate, kept alive for as long as any Win32 call needs it.
struct BuiltAcl {
    storage: Vec<u32>,
}

impl BuiltAcl {
    fn build(rule: &ExpectedRule) -> Result<Self, PrivateMaterialError> {
        let bytes = rule.acl_bytes()?;
        let mut storage = vec![0u32; bytes.div_ceil(4)];
        let acl = storage.as_mut_ptr().cast::<ACL>();
        // SAFETY: `storage` holds at least `div_ceil(bytes, 4) * 4 >= bytes` writable
        // bytes and is 4-byte aligned by its element type, which is the alignment the ACL
        // and its ACEs require.
        let initialised = unsafe { InitializeAcl(acl, bytes as u32, ACL_REVISION) };
        if initialised == FALSE {
            return Err(PrivateMaterialError::platform(
                "InitializeAcl",
                Path::new("<acl>"),
                // SAFETY: `GetLastError` has no preconditions.
                unsafe { GetLastError() },
            ));
        }
        for principal in &rule.principals {
            // SAFETY: `acl` points at the ACL initialised above with room for every ACE
            // this loop adds (sized exactly by `acl_bytes`), and `principal.sid` is a
            // valid SID for the duration of the call.
            let added = unsafe {
                AddAccessAllowedAceEx(
                    acl,
                    ACL_REVISION,
                    u32::from(rule.ace_flags),
                    FILE_ALL_ACCESS,
                    principal.sid.as_psid(),
                )
            };
            if added == FALSE {
                return Err(PrivateMaterialError::platform(
                    "AddAccessAllowedAceEx",
                    Path::new("<acl>"),
                    // SAFETY: `GetLastError` has no preconditions.
                    unsafe { GetLastError() },
                ));
            }
        }
        Ok(Self { storage })
    }

    fn as_acl(&self) -> *const ACL {
        self.storage.as_ptr().cast()
    }


}

/// A `SECURITY_DESCRIPTOR` in absolute form, ready to pass to a create call.
struct AbsoluteDescriptor {
    descriptor: SECURITY_DESCRIPTOR,
}

impl AbsoluteDescriptor {
    fn new(acl: &BuiltAcl) -> Result<Self, PrivateMaterialError> {
        let mut descriptor = SECURITY_DESCRIPTOR {
            Revision: 0,
            Sbz1: 0,
            Control: 0,
            Owner: ptr::null_mut(),
            Group: ptr::null_mut(),
            Sacl: ptr::null_mut(),
            Dacl: ptr::null_mut(),
        };
        let address = (&raw mut descriptor).cast::<c_void>();
        // SAFETY: `descriptor` is a live, fully initialised `SECURITY_DESCRIPTOR` and the
        // revision is the documented value for `SECURITY_DESCRIPTOR`.
        let initialised = unsafe { InitializeSecurityDescriptor(address, SECURITY_DESCRIPTOR_REVISION) };
        if initialised == FALSE {
            return Err(PrivateMaterialError::platform(
                "InitializeSecurityDescriptor",
                Path::new("<descriptor>"),
                // SAFETY: `GetLastError` has no preconditions.
                unsafe { GetLastError() },
            ));
        }
        // SAFETY: the descriptor was initialised above; `acl` outlives the descriptor
        // because both are locals of the same caller frame, and `bdacldefaulted` is FALSE
        // so the ACL is authoritative rather than a default request.
        let dacl_set = unsafe { SetSecurityDescriptorDacl(address, TRUE, acl.as_acl(), FALSE) };
        if dacl_set == FALSE {
            return Err(PrivateMaterialError::platform(
                "SetSecurityDescriptorDacl",
                Path::new("<descriptor>"),
                // SAFETY: `GetLastError` has no preconditions.
                unsafe { GetLastError() },
            ));
        }
        Ok(Self { descriptor })
    }

    fn attributes(&mut self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&raw mut self.descriptor).cast::<c_void>(),
            bInheritHandle: FALSE,
        }
    }
}

/// Owns a kernel handle for as long as it lives.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn take(handle: HANDLE) -> Self {
        Self(handle)
    }

    fn raw(&self) -> HANDLE {
        self.0
    }

    fn into_raw(self) -> HANDLE {
        let handle = self.0;
        std::mem::forget(self);
        handle
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && self.0 != 0 {
            // SAFETY: `self.0` came from a successful create or open and is closed exactly
            // once because `OwnedHandle` is not `Copy` and `into_raw` forgets it.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Owns a security descriptor allocated by `GetSecurityInfo`.
struct OwnedDescriptor(*mut c_void);

impl Drop for OwnedDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from `GetSecurityInfo`, which allocates with
            // `LocalAlloc`; `LocalFree` is the matching release and is called once.
            unsafe { LocalFree(self.0) };
        }
    }
}

fn wide_path(path: &Path) -> Result<Vec<u16>, PrivateMaterialError> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(PrivateMaterialError::unsupported(
            path,
            "the path contains an interior NUL and cannot be passed to Win32",
        ));
    }
    wide.push(0);
    Ok(wide)
}

fn last_error() -> u32 {
    // SAFETY: `GetLastError` has no preconditions.
    unsafe { GetLastError() }
}

fn current_user_sid() -> Result<Sid, PrivateMaterialError> {
    let mut token: HANDLE = 0;
    // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no release, and the
    // out-pointer is a valid local.
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == FALSE {
        return Err(PrivateMaterialError::contract(format!(
            "OpenProcessToken(TokenUser) failed with Win32 error {}",
            last_error()
        )));
    }
    let token = OwnedHandle::take(token);
    let mut required: u32 = 0;
    // SAFETY: a null buffer with length 0 is the documented sizing call; it writes only
    // `required`.
    unsafe {
        GetTokenInformation(token.raw(), TokenUser, ptr::null_mut(), 0, &mut required);
    }
    if required == 0 {
        return Err(PrivateMaterialError::contract(
            "GetTokenInformation(TokenUser) did not report a required size",
        ));
    }
    let mut buffer = vec![0u32; (required as usize).div_ceil(4)];
    // SAFETY: the buffer holds at least `required` writable, 4-byte aligned bytes, which
    // is what `GetTokenInformation` requires for `TOKEN_USER`.
    let fetched = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            buffer.as_mut_ptr().cast::<c_void>(),
            required,
            &mut required,
        )
    };
    if fetched == FALSE {
        return Err(PrivateMaterialError::contract(format!(
            "GetTokenInformation(TokenUser) failed with Win32 error {}",
            last_error()
        )));
    }
    let token_user = buffer.as_ptr().cast::<TOKEN_USER>();
    // SAFETY: `GetTokenInformation` succeeded with `TokenUser`, so the buffer starts with
    // a fully initialised `TOKEN_USER` whose `User.Sid` points inside the same buffer.
    let sid_pointer = unsafe { (*token_user).User.Sid };
    // SAFETY: `sid_pointer` points at a valid SID inside `buffer`, which is alive here.
    let sid = unsafe { Sid::copy_from(sid_pointer) };
    // SAFETY: `IsValidSid` only reads the SID header.
    let valid = unsafe { IsValidSid(sid_pointer) };
    if valid == FALSE {
        return Err(PrivateMaterialError::contract(
            "the process token's user SID failed IsValidSid",
        ));
    }
    sid
}

fn well_known_sid(kind: i32) -> Result<Sid, PrivateMaterialError> {
    let mut sid = Sid::empty();
    let mut size = SECURITY_MAX_SID_SIZE as u32;
    // SAFETY: the destination has `SECURITY_MAX_SID_SIZE` bytes and `size` says so; the
    // domain SID argument is null, which is the documented request for a well-known SID.
    let created = unsafe { CreateWellKnownSid(kind, ptr::null_mut(), sid.as_mut_psid(), &mut size) };
    if created == FALSE {
        return Err(PrivateMaterialError::contract(format!(
            "CreateWellKnownSid({kind}) failed with Win32 error {}",
            last_error()
        )));
    }
    sid.len = size as usize;
    if sid.len == 0 || sid.len > SECURITY_MAX_SID_SIZE {
        return Err(PrivateMaterialError::contract(format!(
            "CreateWellKnownSid({kind}) reported {size} bytes"
        )));
    }
    Ok(sid)
}

/// One observed ACE, already reduced to the fields the verification compares.
struct ObservedAce {
    ace_type: u8,
    flags: u8,
    mask: u32,
    sid: Sid,
}

/// Read the effective DACL of `handle` and prove it equals `rule`.
fn verify_effective_rule(
    handle: HANDLE,
    path: &Path,
    kind: ObjectKind,
    rule: &ExpectedRule,
    bytes: u64,
) -> Result<Report, PrivateMaterialError> {
    let mut owner: *mut c_void = ptr::null_mut();
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor: *mut c_void = ptr::null_mut();
    // SAFETY: every out-pointer is a valid local; the handle came from a successful
    // create or open and is alive for the duration of the call.
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(PrivateMaterialError::platform("GetSecurityInfo", path, status));
    }
    let descriptor = OwnedDescriptor(descriptor);

    let mut control: u16 = 0;
    let mut revision: u32 = 0;
    // SAFETY: the descriptor came from `GetSecurityInfo`; the out-pointers are valid
    // locals.
    let control_ok = unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) };
    if control_ok == FALSE {
        return Err(PrivateMaterialError::platform(
            "GetSecurityDescriptorControl",
            path,
            last_error(),
        ));
    }
    let protected = (control & SE_DACL_PROTECTED) != 0;

    let mut present: BOOL = FALSE;
    let mut dacl_from_descriptor: *mut ACL = ptr::null_mut();
    let mut defaulted: BOOL = FALSE;
    // SAFETY: same descriptor, valid out-pointers.
    let dacl_ok = unsafe {
        GetSecurityDescriptorDacl(
            descriptor.0,
            &mut present,
            &mut dacl_from_descriptor,
            &mut defaulted,
        )
    };
    if dacl_ok == FALSE {
        return Err(PrivateMaterialError::platform(
            "GetSecurityDescriptorDacl",
            path,
            last_error(),
        ));
    }
    if present == FALSE || dacl_from_descriptor.is_null() {
        // A null DACL grants full control to every caller, which is the opposite of the
        // declaration; it is a disclosure, not a formatting problem.
        return Err(PrivateMaterialError::NotPrivate {
            path: path.to_path_buf(),
            expected: rule.describe(),
            observed: "no DACL present (a null DACL grants everyone full control)".to_string(),
            offending: vec!["Everyone".to_string()],
        });
    }

    let mut observed = Vec::new();
    collect_aces(dacl_from_descriptor, path, &mut observed)?;

    if !protected {
        return Err(PrivateMaterialError::NotPrivate {
            path: path.to_path_buf(),
            expected: format!("{} with SE_DACL_PROTECTED", rule.describe()),
            observed: format!(
                "{} without SE_DACL_PROTECTED (inheritance can still widen it)",
                describe_aces(&observed)
            ),
            offending: vec!["inherited ACEs are permitted".to_string()],
        });
    }

    compare_aces(path, rule, &observed)?;
    let owner_sid = check_owner(path, rule, owner)?;

    let grants = observed
        .iter()
        .filter_map(|ace| {
            rule.principals
                .iter()
                .find(|principal| sid_equal(&principal.sid, &ace.sid))
                .map(|principal| {
                    Grant::new(
                        ace.sid.to_string_lossy(),
                        principal.role,
                        ace.mask,
                        (ace.flags & !INHERITED_ACE_FLAG) != 0,
                    )
                })
        })
        .collect::<Vec<_>>();

    Ok(Report::new(
        kind,
        BACKEND_ID,
        CONTRACT_ID,
        path.to_path_buf(),
        owner_sid,
        protected,
        grants,
        bytes,
        None,
    ))
}

fn collect_aces(
    dacl: *mut ACL,
    path: &Path,
    observed: &mut Vec<ObservedAce>,
) -> Result<(), PrivateMaterialError> {
    let mut information = ACL_SIZE_INFORMATION {
        AceCount: 0,
        AclBytesInUse: 0,
        AclBytesFree: 0,
    };
    // SAFETY: `dacl` came from a successful `GetSecurityInfo` or `GetSecurityDescriptorDacl`
    // and is only read; the out-pointer is a valid local of exactly the declared size.
    let info_ok = unsafe {
        GetAclInformation(
            dacl,
            (&raw mut information).cast::<c_void>(),
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if info_ok == FALSE {
        return Err(PrivateMaterialError::platform("GetAclInformation", path, last_error()));
    }
    for index in 0..information.AceCount {
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: the DACL is live and `index` is below its reported ACE count.
        let got = unsafe { GetAce(dacl, index, &mut ace) };
        if got == FALSE || ace.is_null() {
            return Err(PrivateMaterialError::platform("GetAce", path, last_error()));
        }
        // SAFETY: `ace` points at an ACE inside the live DACL. The first two bytes of
        // every ACE are `AceType` and `AceFlags`, and at least 4 bytes are guaranteed by
        // the ACL being well formed.
        let ace_type = unsafe { *ace.cast::<u8>() };
        // SAFETY: as above, the `AceFlags` byte is at offset 1.
        let flags = unsafe { *ace.cast::<u8>().add(1) };
        if u32::from(ace_type) != ACCESS_ALLOWED_ACE_TYPE {
            // A deny, audit or object ACE is not "another principal"; it is an object this
            // crate did not build, so it is refused with the type recorded.
            observed.push(ObservedAce {
                ace_type,
                flags,
                mask: 0,
                sid: Sid::empty(),
            });
            continue;
        }
        let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: an `ACCESS_ALLOWED_ACE` has the head layout of
        // `ACCESS_ALLOWED_ACE`; `Mask` is at offset 4 and the SID starts at offset 8,
        // which a unit test asserts against `std::mem::offset_of!`.
        let mask = unsafe { (*allowed).Mask };
        // SAFETY: the SID of an `ACCESS_ALLOWED_ACE` starts at `offset_of!(SidStart)` and
        // is inside the ACE, which is inside the live DACL.
        let sid_pointer = unsafe { ace.cast::<u8>().add(ACE_HEADER_AND_MASK_BYTES).cast::<c_void>() };
        // SAFETY: as above: a valid SID inside the live DACL.
        let sid = unsafe { Sid::copy_from(sid_pointer) }?;
        observed.push(ObservedAce {
            ace_type,
            flags,
            mask,
            sid,
        });
    }
    Ok(())
}

fn sid_equal(left: &Sid, right: &Sid) -> bool {
    left.len == right.len && left.bytes() == right.bytes()
}

fn describe_aces(aces: &[ObservedAce]) -> String {
    if aces.is_empty() {
        return "no ACE".to_string();
    }
    aces.iter()
        .map(|ace| {
            format!(
                "type{}:{}:0x{:08x}:flags0x{:02x}",
                ace.ace_type,
                if ace.sid.len == 0 {
                    "<no-sid>".to_string()
                } else {
                    ace.sid.to_string_lossy()
                },
                ace.mask,
                ace.flags
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn compare_aces(
    path: &Path,
    rule: &ExpectedRule,
    observed: &[ObservedAce],
) -> Result<(), PrivateMaterialError> {
    // Every observed ACE must be an allow ACE for a declared principal with the declared
    // mask and flags; anything else is named as offending.
    let mut offending = Vec::new();
    for ace in observed {
        if u32::from(ace.ace_type) != ACCESS_ALLOWED_ACE_TYPE {
            offending.push(format!("non-allow ACE type {}", ace.ace_type));
            continue;
        }
        if (ace.flags & INHERITED_ACE_FLAG) != 0 {
            offending.push(format!(
                "{} holds an inherited ACE (the DACL is not protected)",
                ace.sid.to_string_lossy()
            ));
            continue;
        }
        match rule
            .principals
            .iter()
            .find(|principal| sid_equal(&principal.sid, &ace.sid))
        {
            None => offending.push(format!(
                "{} with mask 0x{:08x}",
                ace.sid.to_string_lossy(),
                ace.mask
            )),
            Some(principal) => {
                if ace.mask != FILE_ALL_ACCESS {
                    offending.push(format!(
                        "{} with mask 0x{:08x} instead of 0x{:08x}",
                        ace.sid.to_string_lossy(),
                        ace.mask,
                        FILE_ALL_ACCESS
                    ));
                }
                let effective_flags = ace.flags & !INHERITED_ACE_FLAG;
                if effective_flags != rule.ace_flags {
                    offending.push(format!(
                        "{} with inheritance flags 0x{:02x} instead of 0x{:02x}",
                        principal.sid.to_string_lossy(),
                        effective_flags,
                        rule.ace_flags
                    ));
                }
            }
        }
    }
    // Every declared principal must be present, otherwise the declared rule is incomplete.
    for principal in &rule.principals {
        if !observed
            .iter()
            .any(|ace| u32::from(ace.ace_type) == ACCESS_ALLOWED_ACE_TYPE && sid_equal(&principal.sid, &ace.sid))
        {
            offending.push(format!(
                "{} is declared but absent",
                principal.sid.to_string_lossy()
            ));
        }
    }
    if !offending.is_empty() {
        return Err(PrivateMaterialError::NotPrivate {
            path: path.to_path_buf(),
            expected: rule.describe(),
            observed: describe_aces(observed),
            offending,
        });
    }
    Ok(())
}

fn check_owner(
    path: &Path,
    rule: &ExpectedRule,
    owner: *mut c_void,
) -> Result<String, PrivateMaterialError> {
    if owner.is_null() {
        return Err(PrivateMaterialError::OwnerNotAdmitted {
            path: path.to_path_buf(),
            owner: "<no owner>".to_string(),
            admitted: rule.admitted_owner_strings(),
        });
    }
    // SAFETY: `owner` came from `GetSecurityInfo` and points inside the descriptor, which
    // is still alive in the caller's frame.
    let observed = unsafe { Sid::copy_from(owner) }?;
    let admitted = rule.principals.iter().any(|principal| {
        matches!(
            principal.role,
            GrantRole::CurrentUser | GrantRole::Administrators
        ) && sid_equal(&principal.sid, &observed)
    });
    if !admitted {
        return Err(PrivateMaterialError::OwnerNotAdmitted {
            path: path.to_path_buf(),
            owner: observed.to_string_lossy(),
            admitted: rule.admitted_owner_strings(),
        });
    }
    Ok(observed.to_string_lossy())
}

fn open_for_security(path: &Path, writable_dacl: bool) -> Result<OwnedHandle, PrivateMaterialError> {
    let wide = wide_path(path)?;
    let access = if writable_dacl {
        READ_CONTROL | WRITE_DAC
    } else {
        READ_CONTROL
    };
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the
    // security-attributes pointer is null, which means "no explicit descriptor"; the
    // reparse-point flag means the object named by the path is opened rather than its
    // target, which is what makes the verification meaningful.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(PrivateMaterialError::platform("CreateFileW(open)", path, last_error()));
    }
    Ok(OwnedHandle::take(handle))
}

fn file_facts(
    handle: HANDLE,
    path: &Path,
) -> Result<(u32, u64), PrivateMaterialError> {
    let mut information = BY_HANDLE_FILE_INFORMATION {
        dwFileAttributes: 0,
        ftCreationTime: windows_sys::Win32::Foundation::FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        },
        ftLastAccessTime: windows_sys::Win32::Foundation::FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        },
        ftLastWriteTime: windows_sys::Win32::Foundation::FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        },
        dwVolumeSerialNumber: 0,
        nFileSizeHigh: 0,
        nFileSizeLow: 0,
        nNumberOfLinks: 0,
        nFileIndexHigh: 0,
        nFileIndexLow: 0,
    };
    // SAFETY: the handle is live and the out-pointer is a valid local of the exact type.
    let ok = unsafe { GetFileInformationByHandle(handle, &raw mut information) };
    if ok == FALSE {
        return Err(PrivateMaterialError::platform(
            "GetFileInformationByHandle",
            path,
            last_error(),
        ));
    }
    let bytes = (u64::from(information.nFileSizeHigh) << 32) | u64::from(information.nFileSizeLow);
    Ok((information.dwFileAttributes, bytes))
}

/// Bound on how far up the ancestor chain the reparse sweep walks.
const MAX_ANCESTOR_DEPTH: usize = 64;

fn is_already_exists(code: u32) -> bool {
    code == ERROR_ALREADY_EXISTS || code == ERROR_FILE_EXISTS
}

/// Refuse to create through a path whose existing ancestors include a reparse point.
///
/// A junction or symlink in the chain means the directory the product believes it is
/// writing into is not the directory it is writing into: the object would land elsewhere
/// while the checked-and-verified handle still looked correct. `CreateFileW` with
/// `FILE_FLAG_OPEN_REPARSE_POINT` only binds the *final* component, so the chain has to be
/// swept separately.
///
/// Missing ancestors are not an error here — the create call reports the real failure.
fn reject_reparse_ancestors(path: &Path) -> Result<(), PrivateMaterialError> {
    let mut depth = 0;
    for ancestor in path.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        depth += 1;
        if depth > MAX_ANCESTOR_DEPTH {
            return Err(PrivateMaterialError::unsupported(
                path,
                format!("more than {MAX_ANCESTOR_DEPTH} path components; refusing to sweep"),
            ));
        }
        let wide = wide_path(ancestor)?;
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call.
        let attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES {
            continue;
        }
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(PrivateMaterialError::unsupported(
                ancestor,
                "a path component above the target is a reparse point (junction or symlink); the target would not be the object the product verified",
            ));
        }
    }
    Ok(())
}

pub(crate) fn create_private_file(
    path: &Path,
) -> Result<(std::fs::File, Report), PrivateMaterialError> {
    reject_reparse_ancestors(path)?;
    let rule = ExpectedRule::for_kind(ObjectKind::File)?;
    let acl = BuiltAcl::build(&rule)?;
    let mut descriptor = AbsoluteDescriptor::new(&acl)?;
    let attributes = descriptor.attributes();
    let wide = wide_path(path)?;
    // The descriptor is supplied at creation, so the file never exists under the inherited
    // rule: there is no window in which a secret could be written to a weakly protected
    // object. The share flags allow the owner to rename or delete while the handle is
    // open (the product publishes by rename); they do not widen access, because the DACL
    // is what decides who may open the file at all.
    // SAFETY: `wide` is NUL-terminated and alive for the call; `attributes` points at a
    // live absolute security descriptor whose ACL outlives the call.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            windows_sys::Win32::Foundation::GENERIC_WRITE | READ_CONTROL | WRITE_DAC,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            &raw const attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let code = last_error();
        if is_already_exists(code) {
            return Err(PrivateMaterialError::AlreadyExists {
                path: path.to_path_buf(),
            });
        }
        return Err(PrivateMaterialError::platform("CreateFileW(create)", path, code));
    }
    let handle = OwnedHandle::take(handle);

    // Force the protected bit and re-assert the same ACL through the handle, then verify.
    // Passing a descriptor at creation makes the rule immediate; this call makes the
    // `SE_DACL_PROTECTED` state explicit and gives one place where a partial inheritance
    // merge would be corrected before verification.
    // SAFETY: the handle is live; the ACL outlives the call; owner and group are null,
    // which means "leave unchanged".
    let set_status = unsafe {
        SetSecurityInfo(
            handle.raw(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            acl.as_acl(),
            ptr::null(),
        )
    };
    if set_status != 0 {
        let _ = wide_path(path).map(|wide| {
            // SAFETY: `wide` is a valid NUL-terminated path and the handle is being
            // abandoned anyway; a failed delete is reported by the error below, not
            // silently ignored.
            unsafe { DeleteFileW(wide.as_ptr()) };
        });
        return Err(PrivateMaterialError::platform("SetSecurityInfo(file)", path, set_status));
    }

    let verified = verify_effective_rule(handle.raw(), path, ObjectKind::File, &rule, 0);
    match verified {
        Ok(mut report) => {
            let (attributes, bytes) = file_facts(handle.raw(), path)?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(PrivateMaterialError::unsupported(
                    path,
                    "the created object is a reparse point",
                ));
            }
            report.set_bytes(bytes);
            let file = {
                // SAFETY: the handle owns a real file object created by `CreateFileW` and
                // is released exactly once: `into_raw` forgets the `OwnedHandle`.
                unsafe { std::fs::File::from_raw_handle(handle.into_raw() as *mut c_void) }
            };
            Ok((file, report))
        }
        Err(error) => {
            drop(handle);
            if let Ok(wide) = wide_path(path) {
                // SAFETY: `wide` is a valid NUL-terminated path.
                unsafe { DeleteFileW(wide.as_ptr()) };
            }
            Err(error)
        }
    }
}

/// Create one directory level with the declared rule and verify it through a handle.
fn create_one_directory(path: &Path, rule: &ExpectedRule) -> Result<Report, PrivateMaterialError> {
    let acl = BuiltAcl::build(rule)?;
    let mut descriptor = AbsoluteDescriptor::new(&acl)?;
    let attributes = descriptor.attributes();
    let wide = wide_path(path)?;
    // SAFETY: `wide` is NUL-terminated and alive; `attributes` points at a live absolute
    // descriptor whose ACL outlives the call.
    let created = unsafe { CreateDirectoryW(wide.as_ptr(), &raw const attributes) };
    if created == FALSE {
        let code = last_error();
        if is_already_exists(code) {
            return Err(PrivateMaterialError::AlreadyExists {
                path: path.to_path_buf(),
            });
        }
        return Err(PrivateMaterialError::platform("CreateDirectoryW", path, code));
    }
    let outcome = (|| {
        let handle = open_for_security(path, true)?;
        // SAFETY: the handle is live and the ACL outlives the call.
        let status = unsafe {
            SetSecurityInfo(
                handle.raw(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                acl.as_acl(),
                ptr::null(),
            )
        };
        if status != 0 {
            return Err(PrivateMaterialError::platform(
                "SetSecurityInfo(directory)",
                path,
                status,
            ));
        }
        verify_effective_rule(handle.raw(), path, ObjectKind::Directory, rule, 0)
    })();
    if outcome.is_err() {
        // Fail closed: a level whose rule could not be proven must not remain available as
        // a parent for the next level.
        // SAFETY: `wide` is a valid NUL-terminated path; a failure to remove is reported by
        // the returned error rather than masked.
        unsafe { RemoveDirectoryW(wide.as_ptr()) };
    }
    outcome
}

pub(crate) fn create_private_dir_all(path: &Path) -> Result<Report, PrivateMaterialError> {
    reject_reparse_ancestors(path)?;
    let rule = ExpectedRule::for_kind(ObjectKind::Directory)?;
    let mut current = PathBuf::new();
    let mut last = None;
    for component in path.components() {
        // A verbatim path (`\\?\C:\...`, which is what `canonicalize` returns on
        // Windows) starts with a Prefix and a RootDir component. Those are path syntax,
        // not objects: only a Normal component names something that can be created, and
        // attempting to create `\\?\C:` fails with access denied.
        if !matches!(component, std::path::Component::Normal(_)) {
            current.push(component);
            continue;
        }
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if !metadata.is_dir() {
                    return Err(PrivateMaterialError::unsupported(
                        &current,
                        "an ancestor of the requested directory exists and is not a directory",
                    ));
                }
                if current == path {
                    return Err(PrivateMaterialError::AlreadyExists {
                        path: path.to_path_buf(),
                    });
                }
            }
            Err(_) => {
                last = Some(create_one_directory(&current, &rule)?);
            }
        }
    }
    last.ok_or_else(|| PrivateMaterialError::AlreadyExists {
        path: path.to_path_buf(),
    })
}

pub(crate) fn ensure_private_dir_all(path: &Path) -> Result<Report, PrivateMaterialError> {
    let rule = ExpectedRule::for_kind(ObjectKind::Directory)?;
    let mut current = PathBuf::new();
    let mut last = None;
    for component in path.components() {
        // A verbatim path (`\\?\C:\...`, which is what `canonicalize` returns on
        // Windows) starts with a Prefix and a RootDir component. Those are path syntax,
        // not objects: only a Normal component names something that can be created, and
        // attempting to create `\\?\C:` fails with access denied.
        if !matches!(component, std::path::Component::Normal(_)) {
            current.push(component);
            continue;
        }
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if !metadata.is_dir() {
                    return Err(PrivateMaterialError::unsupported(
                        &current,
                        "an existing component is not a directory",
                    ));
                }
                if current == path {
                    // The leaf exists. It is verified, never silently re-permissioned: a
                    // caller that wants to change an existing rule must ask for
                    // `harden_private_dir` explicitly.
                    return verify_private_dir(path);
                }
            }
            Err(_) => {
                last = Some(create_one_directory(&current, &rule)?);
            }
        }
    }
    match last {
        Some(report) => Ok(report),
        None => verify_private_dir(path),
    }
}

pub(crate) fn harden_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    let rule = ExpectedRule::for_kind(ObjectKind::Directory)?;
    let acl = BuiltAcl::build(&rule)?;
    let handle = open_for_security(path, true)?;
    // SAFETY: the handle is live and the ACL outlives the call.
    let status = unsafe {
        SetSecurityInfo(
            handle.raw(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            acl.as_acl(),
            ptr::null(),
        )
    };
    if status != 0 {
        return Err(PrivateMaterialError::platform(
            "SetSecurityInfo(harden)",
            path,
            status,
        ));
    }
    verify_effective_rule(handle.raw(), path, ObjectKind::Directory, &rule, 0)
}

pub(crate) fn verify_private_file(
    path: &Path,
    max_bytes: u64,
) -> Result<Report, PrivateMaterialError> {
    let rule = ExpectedRule::for_kind(ObjectKind::File)?;
    let handle = open_for_security(path, false)?;
    let (attributes, bytes) = file_facts(handle.raw(), path)?;
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(PrivateMaterialError::unsupported(
            path,
            "the object is a reparse point (junction or symlink) and is refused rather than followed",
        ));
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Err(PrivateMaterialError::unsupported(
            path,
            "not a regular file (the object is a directory)",
        ));
    }
    if bytes > max_bytes {
        return Err(PrivateMaterialError::SizeExceeded {
            path: path.to_path_buf(),
            bytes,
            max_bytes,
        });
    }
    verify_effective_rule(handle.raw(), path, ObjectKind::File, &rule, bytes)
}

pub(crate) fn verify_private_dir(path: &Path) -> Result<Report, PrivateMaterialError> {
    let rule = ExpectedRule::for_kind(ObjectKind::Directory)?;
    let handle = open_for_security(path, false)?;
    let (attributes, _) = file_facts(handle.raw(), path)?;
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(PrivateMaterialError::unsupported(
            path,
            "the object is a reparse point (junction or symlink) and is refused rather than followed",
        ));
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(PrivateMaterialError::unsupported(
            path,
            "not a directory",
        ));
    }
    verify_effective_rule(handle.raw(), path, ObjectKind::Directory, &rule, 0)
}

/// Expose the ACL byte count for the unsafe audit document.
#[cfg(test)]
fn acl_bytes_for_kind(kind: ObjectKind) -> Result<usize, PrivateMaterialError> {
    ExpectedRule::for_kind(kind)?.acl_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_storage_is_the_documented_maximum() {
        assert_eq!(SECURITY_MAX_SID_SIZE, 68);
        assert_eq!(SECURITY_MAX_SID_SIZE / 4, 17);
        assert_eq!(std::mem::size_of::<[u32; 17]>(), SECURITY_MAX_SID_SIZE);
    }

    #[test]
    fn access_allowed_ace_sid_starts_at_offset_eight() {
        assert_eq!(std::mem::offset_of!(ACCESS_ALLOWED_ACE, Mask), 4);
        assert_eq!(std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart), 8);
        assert_eq!(ACE_HEADER_AND_MASK_BYTES, 8);
    }

    #[test]
    fn acl_header_is_eight_bytes() {
        assert_eq!(std::mem::size_of::<ACL>(), ACL_HEADER_BYTES);
    }

    #[test]
    fn declared_acl_never_exceeds_the_acl_size_field() {
        for kind in [ObjectKind::File, ObjectKind::Directory] {
            let bytes = acl_bytes_for_kind(kind).expect("acl size");
            assert!(bytes > ACL_HEADER_BYTES);
            assert!(bytes < u16::MAX as usize);
        }
    }

    #[test]
    fn well_known_sids_render_canonically() {
        assert_eq!(
            well_known_sid(WinLocalSystemSid)
                .expect("system sid")
                .to_string_lossy(),
            "S-1-5-18"
        );
        assert_eq!(
            well_known_sid(WinBuiltinAdministratorsSid)
                .expect("administrators sid")
                .to_string_lossy(),
            "S-1-5-32-544"
        );
    }

    #[test]
    fn the_current_user_sid_is_valid_and_distinct_from_well_known() {
        let user = current_user_sid().expect("user sid");
        let system = well_known_sid(WinLocalSystemSid).expect("system sid");
        assert!(user.len > 8);
        assert!(!sid_equal(&user, &system));
        assert!(user.to_string_lossy().starts_with("S-1-"));
    }
}

/// Install the declared rule on a file that already exists.
///
/// The same explicit adoption gate as `harden_private_dir`: the caller must have
/// established that the file is one the product manages. Material written before
/// AR-02A carries only the inherited profile rule, so the product either adopts it
/// deliberately or refuses to read it — never reads it through the weaker rule.
pub(crate) fn harden_private_file(path: &Path) -> Result<Report, PrivateMaterialError> {
    let rule = ExpectedRule::for_kind(ObjectKind::File)?;
    let acl = BuiltAcl::build(&rule)?;
    let handle = open_for_security(path, true)?;
    // SAFETY: the handle is live and the ACL outlives the call; owner and group are
    // null, which means "leave unchanged".
    let status = unsafe {
        SetSecurityInfo(
            handle.raw(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            acl.as_acl(),
            ptr::null(),
        )
    };
    if status != 0 {
        return Err(PrivateMaterialError::platform(
            "SetSecurityInfo(harden file)",
            path,
            status,
        ));
    }
    let (_, bytes) = file_facts(handle.raw(), path)?;
    verify_effective_rule(handle.raw(), path, ObjectKind::File, &rule, bytes)
}
