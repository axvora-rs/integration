# Provider contracts (V-COMP-08)

The provider registry guards every explicit provider trait in the ecosystem:
database providers and engines, object stores, job queues and outbox/dead-letter
stores, publishers, signature and key-management providers, notification
transports, service transports, idempotency stores and token transports.

## What enforces coverage

- `contracts/providers.json` maps each `Trait:Type` pair to a contract test or an
  existing suite.
- `axvora-integration-tools check-provider-contracts` scans the ecosystem checkouts for
  production `impl Trait for Type` blocks and **fails closed**: a public
  provider with no registry entry is an error. It also verifies that every
  referenced test or suite file exists (and the named test function when one is
  given), rejects duplicate entries and unknown blanket inheritance.
- `contracts/` holds the shared, provider-neutral suites and their concrete
  instantiations. `contracts/src/lib.rs` is the suite; `contracts/tests/*.rs`
  instantiate it per provider.

Discovery only considers public types in non-test source files. Test doubles
inside `#[cfg(test)]` modules, private helpers and language blanket impls
(`Arc<T>`) are not providers of their own; the registry is the single place a
provider is declared covered.

## Commands

```sh
# Fail-closed coverage check and self-test (stdlib Python only)
cargo run --locked -p axvora-integration-tools -- check-provider-contracts --self-test
cargo run --locked -p axvora-integration-tools -- check-provider-contracts
cargo run --locked -p axvora-integration-tools -- check-provider-contracts --list     # discovery view

# Local contract suites (in-memory SQLite, memory stores, loopback HTTP mock)
cargo test -p axvora-contracts
```

## What runs locally

`axvora-contracts` runs without external services: SQLite in memory for the
database, job-queue, outbox and dead-letter providers; the in-memory job queue,
outbox and dead-letter queue; ML-DSA-44 and SLH-DSA signature round trips; the
memory notification transport; and Mailgun against a loopback HTTP mock
(including provider-failure, header-injection and key-redaction checks).

## What is reused from provider repositories

Live provider suites stay in their owning repository and need disposable
containers or sink services, so they are not run here:

| Provider | Suite |
|---|---|
| PostgreSQL / MySQL database + engine | `data/crates/axvora-db/tests/relational.rs` |
| S3 object store | `storage/crates/axvora-storage/tests/s3_mock.rs` (+ live MinIO) |
| Azure Blob object store | `storage/crates/axvora-storage/tests/azure_mock.rs` (+ live Azurite) |
| Tenant job queue / outbox | `messaging/.../tests/tenant_providers.rs` |
| Redis publisher | `messaging/crates/axvora-messaging/tests/redis_live.rs` |
| Saga store | `messaging/crates/axvora-messaging/src/saga/tests.rs` |
| OpenBao data key / key admin | `crypto/crates/axvora-crypto/tests/openbao_live.rs` |
| Key reference store | `crypto/crates/axvora-crypto/tests/key_reference_store.rs` |
| Envelope encryption | `crypto/crates/axvora-crypto/src/envelope_tests.rs` |
| SMTP transport | `enterprise/crates/axvora-notifications/tests/smtp_live.rs` |
| HTTP / in-process service transport | `runtime/crates/axvora-communication/src/{http,in_process}/tests.rs` |
| Idempotency store | `runtime/crates/axvora-api/src/idempotency/store_tests.rs` |
| Token transports | `integration/examples/newsfeed/tests/oidc_login.rs` |

## Adding a provider

1. Implement the trait and add a contract test (instantiate the shared suite in
   `contracts/tests/`, or point at an existing suite).
2. Add one `providers.json` entry. The coverage check fails until you do.
3. Run `cargo test -p axvora-contracts` and the coverage check.
