# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:21:50Z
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
| HTTP GET /ping (loopback TCP) | 100 | 31.80 | 3144.9 | 302.4 | 383.0 | 1286.6 |
| SQLite IN-MEMORY INSERT | 200 | 6.19 | 32294.5 | 29.0 | 42.7 | 111.8 |
| Transactional Outbox Enqueue | 150 | 8.03 | 18670.4 | 48.5 | 61.5 | 76.5 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 35.42 | 2823.4 | 332.3 | 541.0 | 695.1 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 965.40 | 103.6 | 6960.0 | 28030.2 | 39817.1 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.21 | 2380952.4 | 0.4 | 0.5 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 42166 | 14053.8 | 493.2 | 926.8 | 1227.3 | 231 | 13.0 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.04 | 3.33 | 3.39 |
