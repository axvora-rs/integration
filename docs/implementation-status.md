# Integration implementation status

Snapshot: 2026-12-23.

Scope: the capabilities actually present in the `integration` workspace
(examples, service catalog, provider contracts, benchmarks, templates, SBOM).
This document records implemented state, not roadmap. Capability behavior
lives in the sibling repositories; this repository owns only the composition
examples, fixtures, contracts, and evidence records listed here.

Authority: source code, manifests, tests, and recorded evidence are
authoritative; this table only indexes them. Status uses the dimensions of
`DA-K2`:

- Implementation: `planned`, `partial`, `implemented`, `deprecated`, `removed`.
- Verification: `unverified`, `partially verified`, `verified`.

`partially verified` means named repository tests, checker self-tests, or
dated evidence exist for the claim. No `cargo` command was run for this
snapshot, so nothing is marked `verified` here.

## Capabilities

| Capability | Implementation | Verification | Evidence | Source |
|---|---|---|---|---|
| Executable topology examples (`minimal`, `modular-monolith`, `hybrid`, `newsfeed`, `enterprise-app`, `contracts`, `postgres-app`) | implemented | partially verified | Smoke/integration tests under `examples/*/tests/`; `just examples-check` gate in `justfile` | `examples/`; workspace members in `Cargo.toml` |
| Service catalog contract (`axvora-service-catalog`, `publish = false`) | implemented | partially verified | Exercised against the shared contract suite in `contracts/tests/` | `services/catalog/` (`service.toml`, `src/`) |
| Provider-neutral contract suites and per-provider instantiations | implemented | partially verified | `contracts/tests/`; `just provider-contracts` runs `scripts/check_provider_contracts.py`; coverage record in [provider-contracts.md](provider-contracts.md) | `contracts/` (`src/`, `tests/`, `providers.json`) |
| Benchmark harness and regression budgets (`axvora-benchmarks`, `budgets.json`) | implemented | partially verified | Dated runs under `docs/benchmarks/runs/`; `just perf-bench` / `just perf-budgets` (`scripts/check_perf_budgets.py`); policy in [performance-evidence.md](performance-evidence.md) | `benchmarks/` (`src/`, `benches/`, `budgets.json`) |
| Developer-experience measurement harness (`dx_budgets.json`, `dx_tasks.json`) | implemented | partially verified | Recorded results (`docs/benchmarks/dx-results.json`); `just dx-measure` / `just dx-budgets`; method in [developer-experience.md](developer-experience.md) | `benchmarks/`; `scripts/dx_measure.py` |
| Scaffold templates with drift checking (checksummed copies, `manifest.json`) | implemented | partially verified | `just templates-check` runs `scripts/check_templates.py` (self-test + drift check); see [templates.md](templates.md) | `templates/`; `scripts/check_templates.py` |
| CycloneDX SBOM generation and validation | implemented | partially verified | `just sbom` / `just sbom-check` (`scripts/check_sbom.py`); recorded 2026-12-22 result in [supply-chain.md](supply-chain.md) | `scripts/check_sbom.py`; `justfile` targets `sbom`, `sbom-check` |
| PostgreSQL reference-stack deployment evidence (Compose, split services, recovery drill) | partial | partially verified | Dated drill covering failure recovery, rollback, and timings in [deployment-evidence.md](deployment-evidence.md); not a production deployment claim | `examples/postgres-app/` |

## Limitations

- Recorded benchmark and deployment evidence describe one machine class and
  toolchain window (see [index.md](index.md), Known limitations); they are
  snapshots, not evergreen guarantees (DA-K5).
- Examples exercise sibling-repository capabilities; a green example does
  not verify the sibling capability beyond the composition it runs.
- No test result was reproduced for this snapshot; every verification entry
  rests on the named test, checker, or dated evidence record.
