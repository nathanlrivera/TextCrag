# Contributing to TextCrag

Thank you for your interest in TextCrag!

## Contribution Policy

TextCrag is currently a solo project and is **not accepting outside contributions** (pull requests) at this time. Unsolicited pull requests may be closed without review (the `pull_request` CI workflow trigger remains enabled solely for forks and automated branch/dependency checks).

Bug reports and feature requests are welcome — please open a [GitHub issue](https://github.com/nathanlrivera/TextCrag/issues) using the provided templates. To report a security vulnerability, follow the [Security Policy](SECURITY.md) instead of opening a public issue.

You are free to fork and redistribute TextCrag (in source or binary form) under the terms of the [MIT License](LICENSE). Redistributors must preserve TextCrag's MIT copyright and permission notice and comply with all applicable third-party licenses (`THIRD-PARTY-NOTICES.md` and `licenses/`); keeping the official binary ZIP or macOS `.dmg` / `.app` bundle intact is recommended. Copyright permissions under the MIT License are separate from trademark rights: [TRADEMARKS.md](TRADEMARKS.md) is the policy governing use of the TextCrag name, logo, and branding, not a condition of MIT redistribution.

## Building and Testing a Fork

### Development Setup

1. Install the stable Rust toolchain via [rustup](https://rustup.rs/).
2. On Linux, install the system packages listed in [README.md](README.md#prerequisites).
3. Clone the repository (or your fork):

   ```sh
   git clone https://github.com/<your-username>/TextCrag.git
   cd TextCrag
   ```

### Verification Checks

Make sure formatting, lints, and tests pass locally:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Note that the workspace enforces strict lints (`unwrap_used = "deny"`, `expect_used = "deny"`, `unsafe_op_in_unsafe_fn = "deny"`, and `rustfmt.toml` with `max_width = 100`).
