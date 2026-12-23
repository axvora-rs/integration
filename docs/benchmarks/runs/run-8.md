# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:23:22Z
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
| HTTP GET /ping (loopback TCP) | 100 | 28.52 | 3506.6 | 274.4 | 404.7 | 512.2 |
| SQLite IN-MEMORY INSERT | 200 | 10.76 | 18579.8 | 52.1 | 76.2 | 108.7 |
| Transactional Outbox Enqueue | 150 | 13.07 | 11473.1 | 84.9 | 130.0 | 145.1 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 64.74 | 1544.6 | 660.7 | 825.1 | 900.7 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 991.50 | 100.9 | 7355.0 | 27005.4 | 36506.8 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.24 | 2055498.5 | 0.5 | 0.5 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3001 | 35494 | 11829.0 | 530.7 | 1172.4 | 1801.2 | 204 | 12.9 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.06 | 3.16 | 3.55 |
