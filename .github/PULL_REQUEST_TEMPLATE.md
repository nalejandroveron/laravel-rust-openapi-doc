## Summary

- What changed and why?

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes
- [ ] `cargo test --workspace --all-targets --all-features && cargo test --workspace --doc --all-features` passes
- [ ] `RUSTDOCFLAGS="-Dwarnings" cargo doc --workspace --no-deps --all-features` passes
- [ ] Added or updated tests covering new behavior
- [ ] Updated `README.md` / doc comments if public APIs changed
