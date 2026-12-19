set shell := ["bash", "-euo", "pipefail", "-c"]

fmt-check:
    cargo fmt --all -- --check
check:
    cargo check --workspace --all-targets
check-all:
    cargo check --workspace --all-targets --all-features
test:
    cargo test --workspace --all-features
clippy:
    cargo clippy --workspace --all-targets -- -D warnings
docs:
    cargo doc --workspace --all-features --no-deps
