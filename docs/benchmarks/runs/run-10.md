# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:23:32Z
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
| HTTP GET /ping (loopback TCP) | 100 | 21.84 | 4577.9 | 202.3 | 302.7 | 617.0 |
| SQLite IN-MEMORY INSERT | 200 | 7.29 | 27419.5 | 31.8 | 61.5 | 83.2 |
| Transactional Outbox Enqueue | 150 | 7.80 | 19230.7 | 50.9 | 62.5 | 95.4 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 37.87 | 2640.8 | 376.0 | 477.4 | 565.6 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 914.16 | 109.4 | 6941.8 | 25003.2 | 47245.6 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2538599.4 | 0.4 | 0.5 | 0.6 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 49547 | 16513.6 | 415.1 | 705.5 | 1081.8 | 234 | 13.3 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.65 | 2.77 | 3.40 |
