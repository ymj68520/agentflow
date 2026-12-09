# Composition round acceptance

`RELEASE_BLOCKED`. No commit, push, or merge. Staged entries: 0.

HEAD `af141eaa3b3c45cb7aad2b683792efc5c79cc327` is not the worktree identity.

## Commands

| Command | Exit | Evidence |
|---|---:|---|
| `cargo fmt --all -- --check` | 0 | no diff printed |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | 0 | `/tmp/composition-acceptance/clippy.log` sha256 `cd84906b18c68f5c857dabb6c9aacac61d17f0f148cf64ecd1349705807bf8b2` |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | 0 | 324 result lines, 2903 passed, 0 failed, 0 ignored. Log sha256 `b7212676e41864ffa56d3df4b89a6c8abb0930e3bd12d49f0716bed22766c206` |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | 0 | log sha256 `372a6dfea7fff0ea0666c5f24f274641a7498df5b6feed001ded053309948eb4` |
| Dynamic spec-check sweep | 1 | 40 specialized enumerated. 39 passed. `evidence-epoch-publication-closure` failed. Aggregate `check` passed. Log sha256 `372ecdd36d9d663490fb3b0ca5c7b78ab1da81b812f5879df833c34b41ce86d4` |
| Evidence-epoch oracle, no tamper | 1 | 272 cases, 2 failed, both `Cargo.lock` identity. Expected digest not rewritten. |
| Oracle `--tamper` | 0 for each | 30/30 modes rejected |
| Validator `eev-gen-final0001` | 0 | `RELEASE_BLOCKED`; hostile and power-loss false |
| Validator `--self-check` | 0 | 15/15 negative modes rejected |
| `python3 -I tools/release-probe/verify-independent.py` | 0 | 288/288 `INDEPENDENTLY_VERIFIED`, 0 failed, 0 environment failures. Report sha256 `59422427bb0b6d342c1344abe19eb69c06ed1cc8438904dfdf0274acb663cc26`. | |

## The one gate failure

`spec-check evidence-epoch-publication-closure` exited non-zero:

```text
evidence-epoch-publication-closure model validation errors: 2
error: source tree identity does not match current inputs
error: historical pin drifted: Cargo.lock
```

Cause: this round added the path package `af-composition` to `Cargo.lock`. No crates.io package was added. `serde_json` remains `1.0.151`.

Current lock MD5 `1e4f5208cc35b2b58d8664bbadcba72e`. SHA-256 `37ee85aeec53cd7de0e0317237805035112e4dd800409ad4eb131e8f46fcc422`.

Historical pin, not rewritten: MD5 `8034d85e7de559397c284e5a11ce4d74`, SHA-256 `5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09`.

Oracle cases `EEV-A16` and `EEV-I12` fail for the same reason. The other 270 oracle cases passed.

This is a freeze-check failure, not a hidden pass. The expected pin was not edited to obtain a green oracle.

## Non-claims

`RELEASE_BLOCKED`. Production persistence, production authority, hostile same-UID protection, and real power-loss recovery are not verified. P49-B remains `NOT_AUTHORIZED`.
