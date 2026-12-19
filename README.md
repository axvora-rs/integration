<div align="center">

# AXVORA Integration Workspace

**Runnable examples and compatibility fixtures for composing AXVORA capabilities.**

[![License](https://img.shields.io/badge/License-Apache%202.0-2563eb?style=flat-square)](LICENSE)
[![MSRV](https://img.shields.io/badge/MSRV-1.94-d97706?style=flat-square)](Cargo.toml)

[Framework](https://github.com/axvora-rs/axvora) · [All repositories](https://github.com/orgs/axvora-rs/repositories)

</div>

---

This repository contains runnable examples and compatibility fixtures for
composing AXVORA capabilities. The capability crates themselves are
published on crates.io as `0.0.1` (e.g. `axvora = "0.0.1"`,
`axvora-host = "0.0.1"`); there are no GitHub releases/tags yet — crates.io
is the version record. Example manifests in this repository still resolve
AXVORA dependencies through git pins (`branch = "master"`/`"main"`) pending
the ordered rev-pin propagation in the engineering hardening backlog
(P0-1); during local ecosystem development the coordinator's Cargo patches
resolve those pins to the sibling checkouts. No machine-specific paths are
stored in this repository. Requires Rust 1.94 or newer. Pre-1.0: APIs may change between minor releases.

## Packages

- `example-minimal`: one HTTP service, with a real request and shutdown test.
- `example-modular-monolith`: multiple dependent services in one process.
- `example-hybrid`: independent orders and catalog processes connected through the public HTTP service-call contract, with auth, outage and recovery checks.
- `example-enterprise-app`: synthetic tenant-aware order approval and fulfillment using authorization, audit, workflow, safe document rendering, notifications and isolated SQLite conformance.
- `example-contracts`: service-contract validation and optional AI references.
- `axvora-service-catalog`: a reusable catalog service contract.
- `example-postgres-app`: standalone PostgreSQL starter on published crates.io dependencies (detached from this workspace; see its own README).
- `axvora-benchmarks`: loopback HTTP, in-memory SQLite, ML-DSA and rate-limiter measurements.

All packages here are `publish = false`; they are examples and fixtures,
not published crates.

## Quickstart

```sh
cargo run -p example-minimal
curl http://localhost:3000/hello
curl http://localhost:3000/health/live
```

(The minimal example listens on `127.0.0.1:3000` by default; override with
`AXVORA_LISTEN_ADDR`.)

## Local verification

From the local ecosystem checkout, run:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo check --workspace --all-targets --all-features
cargo test --workspace --all-features
```

The ecosystem root supplies local Cargo patches for the git-pinned sibling
crates during development. No machine-specific paths are stored in this
repository.

Run the performance suite from this repository with
`cargo run --release -p axvora-benchmarks`. It writes a local report to
`docs/benchmarks/results.md`; those measurements describe only the machine and
toolchain used for that run and are not capacity or superiority claims.

The hybrid and enterprise app tests use only synthetic data and loopback or
in-memory infrastructure. Integration CI starts isolated PostgreSQL, MySQL,
MariaDB, Redis, and TLS-enabled OpenBao services and runs their live provider
conformance tests. It also starts an isolated MinIO instance and Mailpit to run
the S3 small-object and multipart upload flows and SMTP delivery. The provider
fixtures use generated bucket names and synthetic data; cloud providers remain
a separate verification layer and are not started implicitly.

## License

Apache-2.0. See [LICENSE](LICENSE).

## Release notes

See [CHANGELOG.md](CHANGELOG.md) for version changes.
