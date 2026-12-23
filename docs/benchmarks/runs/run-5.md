# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:22:00Z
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
| HTTP GET /ping (loopback TCP) | 100 | 24.92 | 4013.6 | 226.5 | 413.6 | 802.2 |
| SQLite IN-MEMORY INSERT | 200 | 6.70 | 29830.9 | 30.6 | 47.5 | 139.8 |
| Transactional Outbox Enqueue | 150 | 8.30 | 18070.8 | 51.6 | 75.8 | 98.7 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 40.85 | 2447.7 | 400.5 | 493.7 | 713.2 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 1141.46 | 87.6 | 9436.7 | 27441.9 | 34934.4 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.23 | 2132578.1 | 0.4 | 0.5 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 34820 | 11604.9 | 552.1 | 1227.1 | 1734.5 | 202 | 12.8 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.66 | 3.90 | 4.19 |
