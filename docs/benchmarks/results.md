# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T20:09:22Z
- Hardware: Apple M5 Max (18 logical CPUs, 49152 MiB RAM), macos aarch64
- Kernel: Darwin 27.4.0 arm64
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05)
- Harness: axvora-benchmarks 0.2.1

## Method

- Smoke benchmark: one operation at a time, 10 discarded warmup iterations (HTTP 50 after a 50 ms server settle; ML-DSA 50), then fixed iteration counts (HTTP/ML-DSA 200, others 100-500), latency from `std::time::Instant`, percentiles (nearest-rank) over the raw samples. HTTP keeps one connection per request (`Connection: close`); ML-DSA uses a fixed 64-byte payload buffer to remove allocator noise from the measured path.
- Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, bounded concurrency 8, 500 ms warmup (discarded), then a fixed 3000 ms measurement window. Throughput = completed requests / measured wall time. CPU (process-wide, 100% = one core) and peak RSS are sampled every 100 ms from `ps -o rss= -o time=` while the load runs.
- Cold start: wall time from spawning a fresh `axvora-benchmarks --cold-start-server` process to the first complete HTTP response, 3 runs.

## Smoke benchmark

| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---|---|---|---|---|---|
| HTTP GET /ping (loopback TCP) | 200 | 44.35 | 4509.8 | 215.875 | 332.459 | 380.209 |
| SQLite IN-MEMORY INSERT | 200 | 6.02 | 33197.1 | 28.250 | 38.583 | 61.833 |
| Transactional Outbox Enqueue | 150 | 7.47 | 20089.6 | 47.750 | 62.416 | 71.208 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 33.40 | 2994.2 | 330.333 | 372.417 | 390.917 |
| Post-Quantum ML-DSA-44 (sign + verify) | 500 | 4538.90 | 110.2 | 6869.708 | 23535.541 | 38532.375 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.20 | 2502615.2 | 0.334 | 0.375 | 0.417 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 52190 | 17394.9 | 404.709 | 575.167 | 1019.625 | 236 | 13.5 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 3.14 | 3.26 | 3.39 |
