# Developer-experience measurements (V-DX-13, V-DX-14)

This document records how "time to first project", scripted agent-style tasks,
and "time to first deployment" are measured in this ecosystem, on which
hardware, and how regressions are tracked.

Requirement mapping:

| Requirement | What this provides |
|---|---|
| **V-DX-13** "Time to first project and real agent tasks are measured" | `axvora-integration-tools dx-measure` (`app` and `tasks` modes), the scripted task fixture `integration/benchmarks/dx_tasks.json`, and the results below. |
| **V-DX-14** "Five-minute first app and fifteen-minute first deployment targets" | Target limits (300 s / 900 s) embedded in the harness, measured totals, and regression budgets in `integration/benchmarks/dx_budgets.json`. |

## Measured hardware and versions

From `integration/docs/benchmarks/dx-results.json` (recorded by the harness,
not typed by hand):

| Item | Value |
|---|---|
| Machine | Apple M5 Max, 18 logical CPUs, 48 GiB RAM |
| OS | macOS 27.4 (Darwin 27.4.0, arm64) |
| Rust | rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 |
| Docker | 29.10.2, Compose v5.6.1 |
| Python | 3.15.3 |
| AXVORA CLI | `axvora/target/debug/axvora`, sha256 `e5b4409e…` (full hash in the JSON) |

Only this hardware class is measured. Numbers from another machine are not
comparable.

## What the harness does

`axvora-integration-tools dx-measure` is stdlib-only and has three measurement
modes:

- **`app`** — `axvora new` in a fresh temporary directory, `axvora build`,
  start the generated binary on a free loopback port with
  `AXVORA_LISTEN_ADDR`, then poll until the first HTTP 200. Records scaffold,
  build, startup, and total seconds.
- **`tasks`** — runs the deterministic task fixture
  `integration/benchmarks/dx_tasks.json`: create project, validate config,
  generate a CRUD resource (which also runs the generated tests), build, run
  the workspace tests, then start the app and request the generated
  `/accounts` route. Each task records a duration and a success flag.
  **This is a scripted CLI task runner, not an LLM agent.**
- **`deploy`** — builds the reference Compose stack
  (`integration/examples/postgres-app/docker-compose.stack.yml`) under a
  disposable project name, with disposable credentials and loopback-only
  ports, then records build, `up --wait` to healthy, first `/health/live` 200,
  first `/ready/db` 200, and total seconds. It tears the stack down with
  `down -v --remove-orphans --rmi local` in a `finally` block.

Every run writes a JSON document containing hardware, tool versions, UTC
timestamp, per-stage seconds, and a `results` list shaped for
`axvora-integration-tools check-perf-budgets`. Temporary projects and Compose resources are removed
unless `--keep` is given. Disposable credentials are generated per deploy run,
written only to a mode-0600 file inside the temporary directory, and never
printed or stored in results.

## Commands

```sh
# Build the CLI the harness measures.
(cd axvora && cargo build -p axvora-cli --locked)

# Prove the harness itself (aggregation, budget derivation, HTTP poller).
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- dx-measure --self-test

# Record runs: app + scripted tasks + deploy, with a summary and budgets.
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- dx-measure --mode all --runs 5 \
  --json-out integration/docs/benchmarks/dx-results.json \
  --derive-budgets integration/benchmarks/dx_budgets.json

# One cold Docker build (not part of the warm-cache budgets).
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- dx-measure --mode deploy --runs 1 --no-cache \
  --json-out integration/docs/benchmarks/dx-deploy-cold.json

# Fail when a new run exceeds a recorded budget.
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- check-perf-budgets \
  --budgets integration/benchmarks/dx_budgets.json \
  --results integration/docs/benchmarks/dx-results.json
```

The harness can also check budgets itself during a run:
`--budgets integration/benchmarks/dx_budgets.json` (it checks only the
operations present in that run, so a single-mode run is valid).

## Results

Five recorded runs of each mode (`integration/docs/benchmarks/dx-results.json`),
seconds, min/median/max:

| Operation | Min | Median | Max |
|---|---:|---:|---:|
| app: scaffold | 0.037 | 0.043 | 0.046 |
| app: build (debug, fresh project, warm Cargo registry) | 6.058 | 6.492 | 8.448 |
| app: startup to first HTTP 200 | 0.104 | 0.110 | 0.115 |
| **app: total** | **6.209** | **6.639** | **8.600** |
| deploy: build (warm Docker layer cache) | 0.837 | 0.897 | 3.035 |
| deploy: up to healthy | 3.436 | 3.840 | 4.134 |
| deploy: up start to first `/health/live` 200 | 3.437 | 3.843 | 4.135 |
| deploy: up start to `/ready/db` 200 | 3.439 | 3.847 | 4.136 |
| **deploy: total (build + first request)** | **4.283** | **4.784** | **6.846** |
| task: create-project | 0.038 | 0.043 | 0.050 |
| task: validate-config | 0.007 | 0.007 | 0.015 |
| task: add-crud-resource (includes generated tests) | 6.654 | 7.035 | 8.164 |
| task: build-app | 0.352 | 0.359 | 0.383 |
| task: run-tests | 0.124 | 0.139 | 0.140 |
| task: serve-and-request | 0.109 | 0.112 | 0.115 |

All 30 scripted task executions across the five runs succeeded (5/5 runs,
6/6 tasks each). The scripted-task sequence totals 7.3–8.9 s per run.

Separate cold Docker build (`--no-cache`, one run,
`integration/docs/benchmarks/dx-deploy-cold.json`): build 25.332 s, up 3.912 s,
first request 3.933 s, **total 29.265 s**. The budgeted deploy runs are warm
cache; this single cold run is recorded for honesty but is not a stable budget
sample.

## Targets (V-DX-14)

| Target | Limit | Worst measured | Pass |
|---|---:|---:|---|
| Five-minute first app | 300 s | 8.600 s | yes |
| Fifteen-minute first deployment | 900 s | 6.846 s warm, 29.265 s cold | yes |

Both are far below their targets on this hardware. The numbers are
single-host, loopback-only measurements; they do not cover multi-host
production deployment, registry pulls over a slow network, or a cold Cargo
registry.

## Regression tracking

`integration/benchmarks/dx_budgets.json` holds one budget per measured
operation. For each operation, `baseline` is the best observed value and
`tolerance` is the observed run-to-run spread rounded up, so the threshold is
the worst value already observed on this hardware. A fresh run is a regression
only when it is worse than anything recorded. The `observed` arrays keep every
recorded sample; they accumulate across harness invocations (an initial
three-run pilot plus the five-run record above), and operations with zero
spread would be excluded rather than given an invented tolerance.

The checker is the existing self-tested
`integration/axvora-integration-tools check-perf-budgets`:

```sh
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- check-perf-budgets --self-test
cargo run --locked -p axvora-integration-tools --manifest-path integration/Cargo.toml -- check-perf-budgets \
  --budgets integration/benchmarks/dx_budgets.json \
  --results integration/docs/benchmarks/dx-results.json
```

A deliberately doubled `dx/app/build` value was rejected with exit 1 and
`REGRESSION dx/app/build / duration_ms: 12984.3220 ms (baseline 5665.9390 ms,
tolerance 49.2%, limit 8453.5810 ms)`, so a failure is not silently accepted.

## What is measured, what is not

Measured: first-project scaffold/build/startup on this machine; a scripted
six-task CLI workflow with success flags; warm-cache and one cold-cache
Compose deployment to first healthy request; both V-DX-14 targets; regression
budgets enforced by a self-tested checker.

Not measured / remaining gaps:

- One machine and architecture only (Apple M5 Max, macOS arm64).
- Cargo registry and Docker base images are already present; a completely
  cold machine (network fetches, no toolchain) is not measured.
- Docker deploy budgets are warm-layer-cache runs; only one cold build was
  recorded.
- No LLM-driven agent tasks: the task runner is explicitly scripted. Real
  model-in-the-loop agent tasks would need a separate, labelled benchmark.
- Multi-host/production deployment, image-pull time, and load behaviour are
  out of scope.
