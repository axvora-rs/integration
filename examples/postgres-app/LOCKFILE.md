# Cargo.lock provenance (postgres-app)

This lockfile is generated in an **isolated** directory without the axvora-rs
coordinator `.cargo/config.toml` path patches, so `cargo build --locked` and
the Dockerfile `RUN cargo build --release --locked` resolve the same git+rev
and crates.io graph as a clean consumer.

## Current pin (2026-12-24)

`Cargo.toml` pins `axvora` git rev **`ac113ebeb2b55e093e7a2efcc94fd9dcbd8da15d`**
(`v0.2.1` tag tip). Earlier pin `9ea94e7…` (`v0.2.1~5`) was corrected after
adversarial review F7.

Verified: isolated `cargo build --locked` and Docker image
`axvora-postgres-app:0.2.2-candidate` (`sha256:3d73c2b122be71236d6ec3630fd785c7f270acbc0ce58f520844edf4e7be10ef`).

Regenerate (use a scratch or `/tmp` path outside the coordinator tree):

```sh
rsync -a --exclude target --exclude Cargo.lock . /tmp/postgres-app-clean/
printf '%s\n' '# isolated' > /tmp/postgres-app-clean/.cargo/config.toml
(cd /tmp/postgres-app-clean && cargo generate-lockfile && cargo build --locked --bin example-postgres-app)
cp /tmp/postgres-app-clean/Cargo.lock .
```

Do not regenerate this lockfile from inside the coordinator tree (path patches
will rewrite sources and break Docker `--locked` builds).
