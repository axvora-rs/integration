# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:22:10Z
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
| HTTP GET /ping (loopback TCP) | 100 | 21.92 | 4562.5 | 190.3 | 288.2 | 1369.4 |
| SQLite IN-MEMORY INSERT | 200 | 6.41 | 31180.4 | 29.3 | 42.9 | 138.6 |
| Transactional Outbox Enqueue | 150 | 7.58 | 19782.8 | 47.3 | 71.2 | 102.6 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 38.17 | 2619.8 | 355.5 | 577.8 | 627.5 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 957.90 | 104.4 | 7093.9 | 24043.3 | 36532.5 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2457002.5 | 0.4 | 0.4 | 0.6 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 41526 | 13840.7 | 505.9 | 834.2 | 1227.9 | 244 | 13.1 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.72 | 2.84 | 3.42 |
