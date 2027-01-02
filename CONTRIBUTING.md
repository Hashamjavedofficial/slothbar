# Contributing

Thank you for helping. Small, focused changes are the easiest to review.

## Before you start

- For a bug, open an issue with steps to reproduce it. For a larger change, open an issue first so we can agree on the approach.
- Report security problems [privately](SECURITY.md), not in an issue.
- Read the [architecture](docs/ARCHITECTURE.md). It shows which crate a change belongs in.

## Checks

These run on every pull request. Please run them first:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check                  # cargo install cargo-deny
python3 scripts/check_links.py    # if you changed documentation
```

On Linux, `scripts/smoke_window.sh target/release/slothbar` opens the window on a virtual display. It needs `xvfb`.

If you change `assets/themes/tokens.json` or the drawings in `scripts/brand`, run `python3 scripts/design/gen_tokens.py`. It needs `fonttools` and `skia-pathops`.

## Review and merge

Every change reaches `main` through a pull request, also the project owner's own. GitHub refuses a direct push. Only the project owner, [@Hashamjavedofficial](https://github.com/Hashamjavedofficial), reviews and merges pull requests. Nobody else has write access, so please work in a fork. Reviews and comments by others are welcome.

## Rules that protect accuracy

- **Never show a missing value as zero.** Return `Reading::Unavailable` with a reason.
- **Never count from totals.** Use `CounterTracker`, which handles resets, wraps, sleep and replaced devices.
- **Never block the interface.** Views read a snapshot. They do not collect, query or wait.
- **Never start a process or a shell to take a reading.** Use the system's API and keep handles open.
- **Ask for a topic only while you show it.** Hold a `DemandGuard` and drop it when the view closes.
- **Fix a bug with a test that fails first.** Do not delete, skip or weaken a test to make a change pass.

## Rules that protect users

- Nothing may contact the network unless the user turned it on. Add every connection to the list in [SECURITY.md](SECURITY.md).
- The application must work without administrator rights. Only `crates/traffic-helper` may run with them, after the user asked for it. It sends numbers and takes no commands. A change to it, to the pipe or to how it starts needs a review by the project owner.
- No code may be injected into another process.
- Unsafe code is denied by default. Windows calls for measurements go in `crates/native`. If another system API needs unsafe code, allow it for one small module. Always say why each block is sound, and point it out in the pull request.
- Leave host names, addresses, user names and local paths out of logs, tests, issues and screenshots.

## Dependencies

Prefer the standard library or a crate that is already used. A new dependency needs a reason, a permissive licence and an active maintainer. Do not copy code from projects whose licence does not allow it. [The research notes](docs/COMPETITIVE_ANALYSIS.md#licence-rules-for-contributors) list some that need care.

## Changes that the project owner must approve

For these, please agree on the approach in an issue before you write code: permissions, privileged helpers, drivers, hardware control, updates, release signing, licensing, wider CI permissions, destructive data migrations and anything that costs money.

By contributing, you agree that your work is licensed under the [Apache License 2.0](LICENSE).
