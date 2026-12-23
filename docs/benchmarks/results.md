# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T03:14:21Z
- Hardware: Apple M5 Max (18 logical CPUs, 49152 MiB RAM), macos aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05)
- Harness: axvora-benchmarks 0.2.1

## Method

- Smoke benchmark: one operation at a time, 10 discarded warmup iterations, then fixed iteration counts (100-500), latency from `std::time::Instant`, percentiles (nearest-rank) over the raw samples.
- Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, bounded concurrency 8, 500 ms warmup (discarded), then a fixed 3000 ms measurement window. Throughput = completed requests / measured wall time. CPU (process-wide, 100% = one core) and peak RSS are sampled every 100 ms from `ps -o rss= -o time=` while the load runs.
- Cold start: wall time from spawning a fresh `axvora-benchmarks --cold-start-server` process to the first complete HTTP response, 3 runs.

## Smoke benchmark

| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---|---|---|---|---|---|
| HTTP GET /ping (loopback TCP) | 100 | 23.50 | 4255.4 | 217.5 | 339.0 | 401.2 |
| SQLite IN-MEMORY INSERT | 200 | 4.64 | 43064.8 | 21.9 | 30.7 | 63.2 |
| Transactional Outbox Enqueue | 150 | 6.07 | 24719.7 | 39.6 | 52.7 | 74.2 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 23.74 | 4212.4 | 231.2 | 287.0 | 338.7 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 34.99 | 2858.3 | 254.1 | 729.5 | 1765.6 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.04 | 11406670.6 | 0.1 | 0.1 | 0.1 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 49174 | 16389.4 | 438.9 | 742.2 | 981.0 | 199 | 10.8 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.19 | 2.30 | 2.65 |
