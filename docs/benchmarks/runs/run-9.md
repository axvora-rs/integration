# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:23:27Z
- Hardware: Apple M5 Max (18 logical CPUs, 49152 MiB RAM), macos aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05)
- Harness: axvora-benchmarks 0.0.1

## Method

- Smoke benchmark: one operation at a time, fixed iteration counts (100-500), latency from `std::time::Instant`, percentiles (nearest-rank) over the raw samples.
- Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, bounded concurrency 8, 500 ms warmup (discarded), then a fixed 3000 ms measurement window. Throughput = completed requests / measured wall time. CPU (process-wide, 100% = one core) and peak RSS are sampled every 100 ms from `ps -o rss= -o time=` while the load runs.
- Cold start: wall time from spawning a fresh `axvora-benchmarks --cold-start-server` process to the first complete HTTP response, 3 runs.

## Smoke benchmark

| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---|---|---|---|---|---|
| HTTP GET /ping (loopback TCP) | 100 | 22.42 | 4460.6 | 182.2 | 400.7 | 427.7 |
| SQLite IN-MEMORY INSERT | 200 | 7.12 | 28070.8 | 32.6 | 52.3 | 75.0 |
| Transactional Outbox Enqueue | 150 | 8.27 | 18138.1 | 53.2 | 71.0 | 78.0 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 37.71 | 2651.8 | 379.0 | 440.2 | 544.6 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 924.25 | 108.2 | 7075.4 | 21877.2 | 29367.6 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2541296.1 | 0.4 | 0.4 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3001 | 40675 | 13555.2 | 487.2 | 1020.5 | 1582.1 | 224 | 13.1 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.35 | 3.62 | 3.73 |
