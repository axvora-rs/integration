# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:26:38Z
- Hardware: Apple M5 Max (18 logical CPUs, 49152 MiB RAM), macos aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05)
- Harness: axvora-benchmarks 0.0.1

## Method

- Smoke benchmark: one operation at a time, 10 discarded warmup iterations, then fixed iteration counts (100-500), latency from `std::time::Instant`, percentiles (nearest-rank) over the raw samples.
- Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, bounded concurrency 8, 500 ms warmup (discarded), then a fixed 3000 ms measurement window. Throughput = completed requests / measured wall time. CPU (process-wide, 100% = one core) and peak RSS are sampled every 100 ms from `ps -o rss= -o time=` while the load runs.
- Cold start: wall time from spawning a fresh `axvora-benchmarks --cold-start-server` process to the first complete HTTP response, 3 runs.

## Smoke benchmark

| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---|---|---|---|---|---|
| HTTP GET /ping (loopback TCP) | 100 | 30.35 | 3294.8 | 306.5 | 362.8 | 403.3 |
| SQLite IN-MEMORY INSERT | 200 | 6.04 | 33098.2 | 27.5 | 44.2 | 74.8 |
| Transactional Outbox Enqueue | 150 | 7.08 | 21186.2 | 46.5 | 58.5 | 69.8 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 35.13 | 2846.5 | 342.2 | 416.8 | 436.9 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 862.56 | 115.9 | 6951.2 | 21743.2 | 30553.2 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2546693.6 | 0.4 | 0.4 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 46945 | 15646.3 | 451.6 | 765.3 | 1039.6 | 243 | 13.1 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.35 | 3.51 | 4.14 |
