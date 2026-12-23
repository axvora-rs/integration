# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T13:13:26Z
- Hardware: Apple M5 Max (18 logical CPUs, 49152 MiB RAM), macos aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew), cargo 1.100.1 (3acc79c0c 2026-11-05) (Homebrew)
- Harness: axvora-benchmarks 0.2.1

## Method

- Smoke benchmark: one operation at a time, 10 discarded warmup iterations, then fixed iteration counts (100-500), latency from `std::time::Instant`, percentiles (nearest-rank) over the raw samples.
- Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, bounded concurrency 8, 500 ms warmup (discarded), then a fixed 3000 ms measurement window. Throughput = completed requests / measured wall time. CPU (process-wide, 100% = one core) and peak RSS are sampled every 100 ms from `ps -o rss= -o time=` while the load runs.
- Cold start: wall time from spawning a fresh `axvora-benchmarks --cold-start-server` process to the first complete HTTP response, 3 runs.

## Smoke benchmark

| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---|---|---|---|---|---|
| HTTP GET /ping (loopback TCP) | 100 | 15.19 | 6585.2 | 103.458 | 678.500 | 862.583 |
| SQLite IN-MEMORY INSERT | 200 | 7.24 | 27625.6 | 34.833 | 63.375 | 125.708 |
| Transactional Outbox Enqueue | 150 | 8.74 | 17169.8 | 55.041 | 105.250 | 138.458 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 38.06 | 2627.5 | 396.584 | 554.333 | 618.042 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 36.28 | 2756.5 | 317.209 | 819.542 | 943.458 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.04 | 11999904.0 | 0.083 | 0.084 | 0.084 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 56882 | 18959.2 | 281.292 | 1377.916 | 2057.459 | 198 | 11.2 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.69 | 2.74 | 3.01 |
