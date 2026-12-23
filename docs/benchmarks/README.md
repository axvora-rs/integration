# Criterion benchmarks

Run the statistical benchmarks from the integration workspace:

```sh
cargo bench --locked -p axvora-benchmarks --bench performance
```

The suite measures the in-memory rate limiter, ML-DSA-44 signing plus
verification, and a constant-size single-row upsert in an in-memory SQLite
database. Criterion performs warmup and repeated sampling, then stores reports
under `target/criterion/`. The smoke benchmark in `cargo run -p
axvora-benchmarks` discards warmup iterations per operation before the measured
loop (10 by default; 50 for HTTP loopback and ML-DSA after a short server
settle), so first-iteration costs do not inflate the tails. HTTP smoke uses 200
measured connect-per-request samples; ML-DSA uses 500 sign+verify samples over
a fixed 64-byte payload buffer.
The existing `cargo run -p axvora-benchmarks` command runs the smoke benchmark,
the sustained load profile and the cold-start measurement, and writes
`docs/benchmarks/results.md`.

For meaningful comparisons, run on the same machine with the same power and
load conditions. Record `rustc -vV`, `cargo --version`, `uname -a`, and the CPU
model alongside the Criterion output. Compare Criterion baselines from the same
host; these measurements are not production capacity or service-level
guarantees.

## Sustained load profile and cold start (V-PERF-01)

The same `cargo run -p axvora-benchmarks` (or `just perf-bench`) run also
produces two extra sections in `docs/benchmarks/results.md`:

- **Sustained load profile** (blocker: no realistic sustained load profile):
  HTTP `GET /ping` over loopback TCP with bounded concurrency (8 workers), a
  500 ms warmup whose samples are discarded, then a fixed 3 s measurement
  window. It records p50/p95/p99 latency over every completed request,
  throughput (completed requests / measured wall time), process CPU and peak
  RSS. CPU and RSS are sampled every 100 ms from `ps -o rss= -o time=` while the
  load runs, so no extra dependency or `unsafe` FFI is needed. CPU is
  process-wide: 100% is one fully busy core, so the multi-threaded server and
  client together can exceed 100%. If `ps` is unavailable the column reads
  `n/a`; a metric is never fabricated.
- **Cold start**: wall time from spawning a fresh
  `axvora-benchmarks --cold-start-server` process to the first complete HTTP
  response, over 3 runs (min/median/max).

The harness writes the hardware (CPU model, logical CPUs, memory), kernel,
rustc/cargo versions, workload and method alongside the numbers, so a result is
only comparable on the same hardware class.

The sustained-load metrics now have evidence-derived budgets in
`benchmarks/budgets.json` (they stayed within 1.7x over twelve runs on the
documented hardware). The cold-start table (min/median/max) is **not** budgeted
yet: the checker does not ingest those columns. The smoke-benchmark budgets
apply, and the checker ignores the columns it does not model.


## Regression budgets (V-PERF-05)

`benchmarks/budgets.json` holds the machine-readable budgets for the smoke
benchmark. Each budget is evidence-derived, never invented: the baseline is the
better of the recorded runs (`BENCHMARK_RESULTS.md`, `PERFORMANCE_BASELINE.md`
and a local harness run) and the tolerance is the observed run-to-run spread on
the documented hardware (Apple M5 Max, 18 logical CPUs, 48 GiB, macOS 27.4,
rustc 1.100.1), so the threshold equals the worse recorded run. Metrics with no
measurable spread at timer granularity are listed under `excluded` instead of
receiving a made-up tolerance. The Criterion suite has no recorded baseline
values, so it has no budgets.

```sh
just perf-bench     # run the smoke benchmark -> docs/benchmarks/results.md
just perf-budgets   # self-test the checker, then check results.md if present
```

The checker is stdlib-only (`axvora-integration-tools check-perf-budgets`) and also accepts
JSON results. It exits 0 when every metric is within budget, 1 on a regression
beyond tolerance, and 2 on missing/malformed/ambiguous input. The
`performance-budgets` CI job always runs the self-test and evaluates a results
artifact when one is supplied (workflow dispatch input `benchmark-results`) or
committed. CI runners are not the documented hardware, so absolute budgets are
only meaningful with results from a comparable host; `--baseline old.md
--results new.md` compares two runs on the same host instead.

## Developer-experience budgets (V-DX-13, V-DX-14)

`dx_budgets.json` holds the same kind of evidence-derived budgets for
first-project, scripted-task and first-deployment timings, produced by
`axvora-integration-tools dx-measure`. The measured results and hardware are recorded in
`dx-results.json` and `../developer-experience.md`; a cold deployment build is
in `dx-deploy-cold.json`.

```sh
just dx-measure   # app + scripted tasks + deploy, 3 runs, refresh budgets
just dx-budgets   # self-test the harness, then check dx-results.json
```
