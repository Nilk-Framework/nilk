## What and why

<!-- What this changes and why. Link the issue: "Closes #123". -->

## How I tested it

<!-- Tests added or run. For Kotlin or Swift changes: the device or simulator, the OS version, and what you checked. Screenshots help. -->

## Checklist

- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass
- [ ] `cargo test --workspace` passes
- [ ] New public APIs have doc comments, and work as builders, `ui!` and `rsx!`
- [ ] Docs updated if behaviour changed
- [ ] No keys, tokens or secrets in logs, errors or `Debug` output (for `needs-security-review` changes)
