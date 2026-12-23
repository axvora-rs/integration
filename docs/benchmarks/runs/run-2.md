# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:09:27Z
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
| HTTP GET /ping (loopback TCP) | 100 | 47.69 | 2096.7 | 411.0 | 860.6 | 1651.8 |
| SQLite IN-MEMORY INSERT | 200 | 12.26 | 16316.2 | 47.0 | 162.5 | 459.8 |
| Transactional Outbox Enqueue | 150 | 16.66 | 9005.1 | 83.2 | 215.0 | 556.2 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 169.33 | 590.6 | 621.8 | 4854.2 | 45499.1 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 1084.25 | 92.2 | 8708.5 | 30625.5 | 40927.8 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2472701.4 | 0.4 | 0.4 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 43718 | 14570.7 | 480.7 | 836.6 | 1348.2 | 219 | 13.4 | 27 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.79 | 3.06 | 3.74 |
