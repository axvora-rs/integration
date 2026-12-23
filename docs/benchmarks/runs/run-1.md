# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:09:18Z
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
| HTTP GET /ping (loopback TCP) | 100 | 55.84 | 1790.8 | 409.9 | 1050.3 | 6335.5 |
| SQLite IN-MEMORY INSERT | 200 | 8.70 | 22995.6 | 39.2 | 68.1 | 177.2 |
| Transactional Outbox Enqueue | 150 | 12.66 | 11846.7 | 70.1 | 123.5 | 858.1 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 55.00 | 1818.1 | 553.8 | 747.1 | 1086.6 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 919.99 | 108.7 | 7295.2 | 19786.4 | 31899.8 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.25 | 2003670.7 | 0.4 | 0.5 | 2.3 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 45261 | 15085.5 | 461.8 | 716.0 | 1160.1 | 234 | 13.4 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.30 | 3.38 | 3.74 |
