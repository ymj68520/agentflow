# P46-04 Mutation Source-Site Inventory

Charter: AF-PHASE-P46-EXECUTION@1 §6. Machine source:
`mutation-source-sites.draft.json` (gate 38), cross-checked by the 14
`p46_mutation_reachability` tests.

## Per-operation classification (production code, `#[cfg(test)]` excluded)

| Site kind | Count | Meaning |
|---|---:|---|
| REAL_MUTATION | 42 | create/write/rename/unlink/set_len/create_dir traced to a release entry |
| LOCK_PROBE | 9 | OpenOptions flock probes that never write or unlink |
| IMPORT | 5 | `use` statements naming mutation types |
| COMMENT | 3 | documentation lines containing a token |
| STRING_LITERAL | 4 | `filesystem_operation:` descriptions in `crash/inventory.rs` |
| **Total token sites** | **63** | |
| Unclassified reachable sites | **0** | |
| Unexplained non-mutating sites | **0** | |

## The three P0-B files, explained

- `bootstrap.rs` (3 sites): one import, two read-only probes
  (`read(true).write(false).create(false)`) plus shared-lock attempts.
- `crash/inventory.rs` (4 sites): every token sits inside a
  `filesystem_operation:` `&'static str`; the module contains no mutation
  call at all.
- `quiescence.rs` (4 sites): one import, one comment, two OpenOptions
  probes using `try_lock_shared`; no production `write_all`/`remove_file`/
  `fs::rename`.
- `exclusion.rs` (2 sites): LOCK_PROBE only — the new cleanup domain never
  creates, writes, renames or unlinks (MR-11).

Dangerous classes stay absent from production durable code: no
`hard_link`, `fs::symlink(`, `remove_dir` or `set_permissions` call exists
outside test modules (MR-06).
