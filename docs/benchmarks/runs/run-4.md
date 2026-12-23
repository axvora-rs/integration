# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:21:55Z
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
| HTTP GET /ping (loopback TCP) | 100 | 28.45 | 3515.5 | 193.7 | 855.1 | 1890.0 |
| SQLite IN-MEMORY INSERT | 200 | 7.22 | 27717.5 | 32.8 | 52.7 | 130.7 |
| Transactional Outbox Enqueue | 150 | 8.62 | 17400.3 | 56.1 | 81.5 | 95.7 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 36.36 | 2749.9 | 345.9 | 458.5 | 715.0 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 1079.62 | 92.6 | 8881.8 | 27000.3 | 45298.7 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.26 | 1901437.1 | 0.4 | 0.5 | 2.1 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3001 | 37530 | 12506.4 | 539.5 | 1056.3 | 1440.0 | 216 | 13.0 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.26 | 3.77 | 4.02 |
