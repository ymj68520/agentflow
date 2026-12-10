# Windows platform adapter (`crates/af-platform-win`)

This note accompanies the `windows/af-win-next2` branch. It states what the adapter
enforces, what it deliberately does not, and how a reviewer can re-check it. The
authoritative description lives in the crate rustdoc; this page is the map.

## Why the crate exists

On POSIX the product protects private material with `chmod 0600` for files and `chmod
0700` for directories, and re-asserts the mode on every read. On Windows the same hooks
were empty no-ops: `std::fs::Permissions` there maps to the read-only file attribute, and
`std` exposes no security-descriptor API. The material the product classifies as private
- `host/supervision.key`, `host/host-state.json`, `host/exit-receipts/*.json` - was
therefore neither protected nor re-verified.

AR-02A closes that hole under a limited grant. The unsafe surface is confined to this one
crate so the other workspace members keep `unsafe_code = "forbid"`.

## Contract identifiers

| Backend | `backend_id()` | `contract_id()` |
|---|---|---|
| Windows | `windows_dacl` | `af-private-material/1:windows_dacl:current_user+system+administrators` |
| POSIX | `posix_mode` | `af-private-material/1:posix_mode:owner-only` |

The identifier changes when the admitted principal set or the access mask changes, so an
older evidence document cannot be read as a statement about the newer rule. Windows
grants each admitted principal `FILE_ALL_ACCESS` (`0x001F_01FF`); POSIX keeps `0600` for
files and `0700` for directories.

## Public surface

- `PrivateFile::create` / `write_all` / `sync_all` / `report` / `path`
- `PrivateDirectory` with `report` / `path`
- `create_private_dir_all`, `ensure_private_dir_all`, `harden_private_dir`,
  `harden_private_file`
- `verify_private_file`, `verify_private_dir`
- `backend_id`, `contract_id`

Protection is installed on the handle before the first byte is written, and the same
handle is used to read the rule back. A path re-resolution between the check and the write
therefore cannot substitute a different object.

Typed refusals: `Io`, `Platform`, `NotPrivate`, `UnsupportedObject`, `OwnerNotAdmitted`,
`SizeExceeded`, `AlreadyExists`, `ContractUnavailable`.

## Lint policy

The crate opts out of `[lints] workspace = true` on one point only:

```toml
[lints.rust]
unsafe_code = "allow"
unsafe_op_in_unsafe_fn = "deny"
```

`unsafe_op_in_unsafe_fn = "deny"` forces every unsafe operation into an explicit block with
its own `SAFETY` note, so an `unsafe fn` cannot silently inherit the unsafe context. Every
other workspace member still inherits `unsafe_code = "forbid"`.

## What a passing call proves

Exactly one thing: the object this handle names carries the declared access rule, verified
by reading the rule back.

## What it does not provide

- file or volume object identity (AR-01A)
- durable publication or directory durability (AR-01B)
- durable owner/fence or owner generation (AR-02B)
- process identity or exit authority (AR-03)

It also makes no claim about crash consistency, about identity over time, or about
resisting a principal that already holds system-level control.

## Re-checking it

```
cargo metadata --offline --locked --no-deps      # 27 members, af-platform-win present
cargo test -p af-platform-win --test af_platform_win_private_material
cargo test -p af-composition --test af_winsec_host_security
```

The composition-side targets are `af_win03_os_contract`, `af_win05a_platform_authority`,
`af_win05a1_platform_admission`, `af_win05a_secure_random_contract`,
`af_winsec_authority_record_publication` and `af_winsec_host_security`. They use a
synthetic directory owned by the running account and assert typed refusals rather than
comparing permission strings.
