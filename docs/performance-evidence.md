# Performance evidence (V-PERF-04, V-EVID-06)

Requirement **V-EVID-06 "Performance evidence"** (`note/vision/registry.json`):
*benchmarks are reproducible; regressions are tracked*. Thirteen runs of the
integration benchmark harness on the documented hardware are kept verbatim in
`docs/benchmarks/runs/run-1.md` … `run-13.md`. Nothing is cherry-picked: every
run, including the one that first exceeded a budget, is part of the evidence.
Seven runs (1–7) predate the warmup fix, six (8–13) follow it.

## Environment (recorded in every run)

- Hardware: Apple M5 Max, 18 logical CPUs, 49152 MiB RAM, macOS aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05)
- Harness: axvora-benchmarks 0.0.1

## Workload

- **Smoke**: one operation at a time, 10 discarded warmup iterations, then fixed
  iteration counts (100–500), latency from the monotonic `std::time::Instant`,
  nearest-rank p50/p95/p99. Operations: loopback HTTP GET, SQLite in-memory
  insert, outbox enqueue, durable job lifecycle, ML-DSA-44 sign+verify,
  token-bucket limiter.
- **Sustained**: HTTP GET /ping over loopback TCP, one connection per request,
  8 workers, 500 ms discarded warmup, 3000 ms measurement window; throughput,
  percentiles, process CPU and peak RSS sampled every 100 ms.
- **Cold start**: spawn a fresh server process, measure to the first complete
  HTTP response, 3 launches per run.

### Harness defect fixed (not the number)

The smoke operations had **no warmup**: the first iteration paid one-time costs
(server/TCP startup, the first SQLite statement, the first signature) and those
outliers land directly in p95/p99. Ten discarded warmup iterations were added
per operation in `benchmarks/src/main.rs` before the measured loop. Iteration
counts and the table schema are unchanged, so old and new runs stay comparable.
The effect is visible in the tails (max over runs, before → after):

| Operation / metric | Runs 1–7 | Runs 8–13 |
|---|---:|---:|
| Job lifecycle / p99 (µs) | 45499.1 | 900.7 |
| HTTP GET / p99 (µs) | 6335.5 | 617.0 |
| SQLite insert / p99 (µs) | 459.8 | 108.7 |
| Outbox enqueue / p99 (µs) | 858.1 | 145.1 |
| ML-DSA-44 / p99 (µs) | 45298.7 | 47245.6 |

ML-DSA-44 did not improve: its spread is scheduler and power-state noise, not a
first-iteration cost. Timing already uses the monotonic clock, so there was no
clock defect to fix.

## Commands

```sh
cargo run --offline -p axvora-benchmarks          # one run -> docs/benchmarks/results.md
cargo run --locked -p axvora-integration-tools -- compare-benchmark-runs --self-test
# multi-run median classification (all post-fix runs):
cargo run --locked -p axvora-integration-tools -- compare-benchmark-runs --runs \
    docs/benchmarks/runs/run-8.md docs/benchmarks/runs/run-9.md \
    docs/benchmarks/runs/run-10.md docs/benchmarks/runs/run-11.md \
    docs/benchmarks/runs/run-12.md docs/benchmarks/runs/run-13.md
cargo run --locked -p axvora-integration-tools -- check-perf-budgets --results docs/benchmarks/runs/run-13.md
```

`axvora-integration-tools compare-benchmark-runs --runs` reports median, min, max and the `max/min`
ratio per metric over every supplied run; it never drops a run.

## Tolerance policy

- A metric is **reproducible** when `max/min` over the runs is at most **2.0**
  (100 %), the documented `--default-tolerance` ceiling.
- A reproducible metric is **budgeted** in `benchmarks/budgets.json` with the
  observed spread as tolerance (`max/min - 1`, rounded up to 3 decimals) and the
  better observed value as baseline; a regression is a value worse than
  anything already recorded.
- A metric whose spread exceeds 2.0×, or whose values are at timer
  granularity, is **not budgeted** and listed under `excluded` with a reason.

## Multi-run evidence (post-fix runs 8–13, median over 6 runs)

| Operation | Metric | Median | Min | Max | Ratio | Classification |
|---|---|---:|---:|---:|---:|---|
| HTTP GET /ping | p50 (µs) | 219.2 | 172.0 | 306.5 | 1.78× | budgeted |
| HTTP GET /ping | p95 (µs) | 336.6 | 300.0 | 404.7 | 1.35× | budgeted |
| HTTP GET /ping | p99 (µs) | 415.5 | 310.7 | 617.0 | 1.99× | budgeted (wide) |
| HTTP GET /ping | throughput (ops/s) | 4461.1 | 3294.8 | 5152.6 | 1.56× | budgeted |
| SQLite insert | p50 (µs) | 32.2 | 27.5 | 52.1 | 1.89× | budgeted |
| SQLite insert | p95 (µs) | 48.2 | 41.2 | 76.2 | 1.85× | budgeted |
| SQLite insert | p99 (µs) | 74.9 | 57.2 | 108.7 | 1.90× | budgeted |
| SQLite insert | throughput (ops/s) | 28704.2 | 18579.8 | 33098.2 | 1.78× | budgeted |
| Outbox enqueue | p50 (µs) | 52.0 | 42.5 | 84.9 | 2.00× | not budgeted |
| Outbox enqueue | p95 (µs) | 66.8 | 54.6 | 130.0 | 2.38× | not budgeted |
| Outbox enqueue | p99 (µs) | 83.2 | 69.8 | 145.1 | 2.08× | not budgeted |
| Outbox enqueue | throughput (ops/s) | 18684.4 | 11473.1 | 22998.9 | 2.00× | not budgeted |
| Job lifecycle | p50 (µs) | 359.1 | 299.4 | 660.7 | 2.21× | not budgeted |
| Job lifecycle | p95 (µs) | 433.8 | 331.9 | 825.1 | 2.49× | not budgeted |
| Job lifecycle | p99 (µs) | 507.3 | 356.9 | 900.7 | 2.52× | not budgeted |
| Job lifecycle | throughput (ops/s) | 2749.2 | 1544.6 | 3318.3 | 2.15× | not budgeted |
| ML-DSA-44 | p50 (µs) | 6946.5 | 6796.2 | 7355.0 | 1.08× | budgeted |
| ML-DSA-44 | p95 (µs) | 22608.7 | 16859.4 | 27005.4 | 1.60× | budgeted (wide) |
| ML-DSA-44 | p99 (µs) | 36479.1 | 29367.6 | 47245.6 | 1.61× | budgeted (wide) |
| ML-DSA-44 | throughput (ops/s) | 112.3 | 100.9 | 122.3 | 1.21× | budgeted |
| Rate limiter | p50/p95/p99 (µs) | 0.4–0.5 | 0.4 | 0.6 | ≤1.50× | not budgeted (granularity) |
| Rate limiter | throughput (ops/s) | 2543994.9 | 2055498.5 | 2620655.0 | 1.27× | not budgeted (granularity) |
| Sustained load | p50 (µs) | 465.2 | 415.1 | 530.7 | 1.28× | budgeted |
| Sustained load | p95 (µs) | 816.9 | 705.5 | 1172.4 | 1.66× | budgeted |
| Sustained load | p99 (µs) | 1173.8 | 1039.6 | 1801.2 | 1.73× | budgeted |
| Sustained load | throughput (ops/s) | 15022.5 | 11829.0 | 16513.6 | 1.40× | budgeted |
| Sustained load | CPU (%) | 237.5 | 204.0 | 248.0 | 1.22× | within 2×, unbudgeted |
| Sustained load | peak RSS (MiB) | 13.1 | 12.9 | 13.3 | 1.03× | within 2×, unbudgeted |
| Cold start | median (ms) | 3.3 | 2.8 | 3.6 | 1.31× | within 2×, unbudgeted |
| Cold start | max (ms) | 3.6 | 3.4 | 4.1 | 1.22× | within 2×, unbudgeted |

The sustained and cold-start numbers are unchanged by the warmup fix, so they
were also checked across all 13 runs: throughput 1.42×, p50 1.33×, p95 1.74×,
p99 1.70×, CPU 1.23×, RSS 1.05×; cold start median 1.41×, max 1.24×.

## Why the unstable metrics are not budgeted

- **Job lifecycle** (2.15×–2.52×) and **outbox enqueue tails/throughput**
  (2.0×–2.38×): a SQLite-backed multi-statement lifecycle plus tokio scheduling
  on a shared host. The spread is at or beyond the 2× reproducibility ceiling, so
  a budget that wide cannot separate noise from a regression. They remain
  recorded and compared, just not gated.
- **Rate limiter**: the whole operation takes ~0.2 ms and each sample is
  0.4–0.6 µs, one or two timer ticks. The ratio looks stable but measures clock
  granularity, so it has no meaningful budget.
- **Smoke tails in general**: at 100–200 samples the p99 is an order statistic
  built from the worst one or two samples. They are budgeted only where the
  multi-run spread is genuinely under 2×, with that wide tolerance stated.

## Regression tracking

`just perf-budgets` self-tests `axvora-integration-tools check-perf-budgets` and evaluates a
results artifact against `benchmarks/budgets.json`; the same checker accepts
JSON and a paired `--baseline` run. Sixteen budgets now exist: HTTP, SQLite,
ML-DSA-44 and sustained-load p50/p95/p99/throughput. All six post-fix runs pass
the checker. The `performance-budgets` CI job runs the self-test and evaluates
an artifact when supplied. Cold start is reproducible but has no budget yet
because the checker does not ingest its min/median/max columns.

## Metric → source artifact

| Metric family | Source artifact |
|---|---|
| Smoke p50/p95/p99, throughput, duration | `docs/benchmarks/runs/run-1.md` … `run-13.md`; earlier `results.md` |
| Sustained throughput/latency/CPU/RSS | `docs/benchmarks/runs/run-1.md` … `run-13.md` |
| Cold start min/median/max | `docs/benchmarks/runs/run-1.md` … `run-13.md` |
| Regression budgets and their derivation | `benchmarks/budgets.json`, `docs/benchmarks/README.md` |
| Historical AXVORA benchmark snapshots | `BENCHMARK_RESULTS.md`, `PERFORMANCE_BASELINE.md` (ecosystem root) |
| Developer-experience timings | `docs/benchmarks/dx-results.json`, `benchmarks/dx_budgets.json`, `docs/developer-experience.md` |
| Criterion statistical suite | `cargo bench -p axvora-benchmarks --bench performance` (reports under `target/criterion/`) |

## Not covered

- Other hardware classes, and independent reproduction on another machine.
- A cold machine / cold page cache (runs share a warm build and filesystem).
- Sustained multi-host or network-limited load; the profile is loopback only.
- Cold-start regression budgets (stable, but not ingested by the checker yet).
- Production capacity or service-level guarantees.
- Live external providers (PostgreSQL, MySQL, Redis, MinIO, Azurite, OpenBao,
  SMTP), which need disposable containers or sinks.
