# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-22T01:39:58Z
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
| HTTP GET /ping (loopback TCP) | 100 | 16.10 | 6209.3 | 146.3 | 192.7 | 478.5 |
| SQLite IN-MEMORY INSERT | 200 | 6.88 | 29084.6 | 30.9 | 52.5 | 107.0 |
| Transactional Outbox Enqueue | 150 | 7.74 | 19383.1 | 49.5 | 62.0 | 69.5 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 35.74 | 2798.0 | 354.3 | 399.4 | 686.8 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 885.13 | 113.0 | 7124.6 | 20157.0 | 30510.1 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.24 | 2116769.5 | 0.4 | 0.4 | 1.3 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 74765 | 24918.8 | 263.0 | 420.3 | 785.4 | 355 | 15.2 | 29 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.36 | 2.65 | 2.94 |
