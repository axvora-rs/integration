# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:23:41Z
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
| HTTP GET /ping (loopback TCP) | 100 | 19.41 | 5152.6 | 172.0 | 300.0 | 310.7 |
| SQLite IN-MEMORY INSERT | 200 | 6.08 | 32901.1 | 28.0 | 43.1 | 57.2 |
| Transactional Outbox Enqueue | 150 | 6.52 | 22998.9 | 42.5 | 54.6 | 72.2 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 30.14 | 3318.3 | 299.4 | 331.9 | 356.9 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 817.52 | 122.3 | 6920.1 | 16859.4 | 38653.5 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.19 | 2615527.9 | 0.4 | 0.4 | 0.4 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 43201 | 14398.7 | 478.9 | 868.5 | 1265.8 | 248 | 13.1 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.88 | 3.49 | 3.72 |
