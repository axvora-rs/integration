# AXVORA Integration documentation

Documentation discovery entry point for the `integration` repository: runnable
examples, compatibility fixtures, and cross-repository evidence for composing
AXVORA capabilities. The repository entry point is [../README.md](../README.md).

## Profile and why

**Profile: Standard** (recorded here per DA-P1), assigned in the AXVORA
documentation migration plan from demonstrated capabilities rather than
repository size (DA-P3).

What evidences the profile: this workspace holds executable examples of
supported composition topologies (`examples/minimal`,
`examples/modular-monolith`, `examples/hybrid`, `examples/newsfeed`,
`examples/enterprise-app`, `examples/contracts`,
`examples/postgres-app`), a reusable service contract (`services/catalog`),
and recorded deployment and benchmark evidence under `docs/`. The migration
plan's capability table lists the triggering capabilities as "examples,
deployment and benchmark evidence" (section 3).

Capability triggers evidenced here:

- Published evidence: benchmark, developer-experience, deployment and SBOM
  records under `docs/`.
- External integrations: provider contract coverage across the ecosystem
  (database, object store, messaging, crypto, notifications, transports).
- Configuration surface: Cargo features and per-example configuration.
- Public composition contracts: the shared service-contract crate and the
  provider-neutral contract suites.

No CLI, network-service deployment responsibility, or AI behavior is owned by
this repository; the examples exercise those capabilities from the sibling
repositories. [implementation-status.md](implementation-status.md) is
maintained under DA-I2 (Standard profile with more than one contract area);
it is a dated snapshot of implemented state, not a roadmap (DA-I4).

No deviation from the documentation architecture standard is recorded (DA-G4).

## Authority

- This repository's documentation is authoritative for its examples, fixtures,
  contracts, and the evidence it records.
- The AXVORA documentation architecture standard (coordinator documentation
  layer) governs structure, ownership, and classification. This repository
  follows it.
- [../README.md](../README.md), [../Cargo.toml](../Cargo.toml), source, tests,
  and manifests remain authoritative over prose for implementation behavior
  (DA-K3).
- Dated records are evidence, not evergreen guarantees (DA-K5). The benchmark,
  developer-experience, deployment, and SBOM documents each describe one
  machine, toolchain, and run window; they are not capacity, superiority, or
  support promises.

## Routes

Grouped by reader need.

**Understand the repository**

- [../README.md](../README.md) - packages, quickstart, monolith-to-hybrid
  cutover, local verification, and the benchmark entry point.
- [../CHANGELOG.md](../CHANGELOG.md) - version changes.
- [implementation-status.md](implementation-status.md) - capability status
  table (implementation/verification, evidence, source) for the workspace.

**Measure performance and developer experience**

- [benchmarks/index.md](benchmarks/index.md) - section entry point for the
  benchmark documents and recorded JSON result files.
- [performance-evidence.md](performance-evidence.md) - benchmark workload,
  tolerance policy, multi-run classification, regression budgets, and what is
  not covered (V-PERF-04, V-EVID-06).
- [developer-experience.md](developer-experience.md) - first-project,
  scripted-task and first-deployment measurement harness, hardware, results and
  targets (V-DX-13, V-DX-14).

**Deploy and operate the reference stack**

- [deployment-evidence.md](deployment-evidence.md) - local container and split
  services evidence for the PostgreSQL starter, with a dated drill covering
  failure recovery, rollback and timings (V-EVID-02, V-DEP-03).

**Verify contracts and supply chain**

- [provider-contracts.md](provider-contracts.md) - provider registry coverage
  and the shared contract suites (V-COMP-08).
- [supply-chain.md](supply-chain.md) - CycloneDX SBOM generation, validation and
  the recorded 2026-12-22 result (V-SC-04).
- [templates.md](templates.md) - versioned scaffold templates and their drift
  checker, plus the topology coverage table.

**Security**

- [../SECURITY.md](../SECURITY.md) - supported versions, private vulnerability
  reporting, and the dependency exception register.

## Recommended reading order

1. [../README.md](../README.md) for the packages and local verification.
2. [benchmarks/index.md](benchmarks/index.md) to reach the measurement records.
3. [performance-evidence.md](performance-evidence.md) and
   [developer-experience.md](developer-experience.md) for what the numbers
   mean and their limits.
4. [deployment-evidence.md](deployment-evidence.md) before running the
   reference Compose stack.

## Related repositories

All links are to the `master` branch (unreleased) unless noted (DA-N4). The
examples compose these repositories; each owns its own capability
documentation.

- [axvora](https://github.com/axvora-rs/axvora) - framework facade, CLI, and
  cross-capability contracts.
- [runtime](https://github.com/axvora-rs/runtime) - HTTP runtime, communication,
  and resilience primitives.
- [data](https://github.com/axvora-rs/data) - database contracts and providers.
- [identity](https://github.com/axvora-rs/identity) - authentication and
  authorization.
- [enterprise](https://github.com/axvora-rs/enterprise) - audit, documents,
  notifications, and workflow.
- [messaging](https://github.com/axvora-rs/messaging) - outbox/inbox and job
  queues.
- [crypto](https://github.com/axvora-rs/crypto) - cryptographic providers.
- [storage](https://github.com/axvora-rs/storage) - storage abstraction and
  providers.
- [foundation](https://github.com/axvora-rs/foundation) - core primitives and
  shared contracts.

## Implementation sources

- [../Cargo.toml](../Cargo.toml) - workspace members, git-pinned AXVORA
  dependencies, shared dependencies, and lint policy.
- `examples/` - one workspace per composition example; each `Cargo.toml`
  declares its features and dependencies.
- `services/catalog/` - the reusable catalog service contract
  (`service.toml`, `src/`).
- `contracts/` - the provider-neutral contract suite (`src/`), its per-provider
  instantiations (`tests/`), and `providers.json`.
- `benchmarks/` - the `axvora-benchmarks` harness (`src/`, `benches/`) and the
  budget/task inputs `budgets.json`, `dx_budgets.json`, `dx_tasks.json`.
- `scripts/` - the Rust tooling crate (`tools/axvora-integration`) and the DX/deploy measurement harness.
- `templates/` - checksummed scaffold template copies and `manifest.json`.

## Verification sources

- [../justfile](../justfile) - workspace gates and the focused targets
  (`examples-check`, `templates-check`, `perf-bench`, `perf-budgets`,
  `dx-measure`, `dx-budgets`, `sbom`, `sbom-check`, `provider-contracts`,
  `perf-repro`).
- [../.github/workflows/ci.yml](../.github/workflows/ci.yml) - CI verification
  and live provider conformance.
- [../.github/workflows/sbom.yml](../.github/workflows/sbom.yml) - SBOM
  generation and artifact upload.
- `examples/*/tests/` - smoke and integration tests for the minimal,
  modular-monolith, hybrid, newsfeed, enterprise-app and postgres-app examples.
- `contracts/tests/` - concrete provider instantiations of the shared suite.
- `tools/axvora-integration` - each checker and harness has a `--self-test` mode.

## Known limitations and open items

- Recorded benchmarks describe one hardware class (Apple M5 Max, macOS arm64)
  and one toolchain; numbers from another machine are not comparable.
- Dated evidence files are snapshots. They are not updated automatically and do
  not become evergreen guarantees by being linked here.
- Moving the benchmark result files to `docs/validation/benchmarks/` is
  deferred by the migration plan (section 5); filenames are preserved.
- [implementation-status.md](implementation-status.md) is a dated snapshot
  (2026-12-23): no `cargo` command was run to produce it, so its rows are at
  most `partially verified` (DA-K2).
- The documentation checker validates relative links, Markdown heading
  anchors, and reachability; HTML `id`/`name` anchors are not validated, and
  cross-repository links are verified separately (DA-V2).

## Release

- [Version policy](version-policy.md) - authoritative release line (`0.2.1`, maintainer decision 2026-12-23) and pinning guidance.
