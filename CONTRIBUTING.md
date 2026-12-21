# Contributing to Screen Answer

Keep changes small. Use English for user-facing text, documentation and commit messages. Write a short, single-line commit subject.

## Before opening a pull request

Use Rust 1.89 or later and run:

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Describe what changed, which platforms you tested and what remains unverified. For tray changes, use the [synthetic demo](GUIDE.md#controls-and-tray-display) rather than real screenshots. See the [integration tests](GUIDE.md#development-and-verification-limits) for platform requirements.

Never include API keys, personal screenshots or unredacted logs in a report. Report vulnerabilities [privately](SECURITY.md).
