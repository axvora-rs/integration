# AXVORA Benchmark Results

## Environment

- Date (UTC): 2026-12-23T00:22:05Z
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
| HTTP GET /ping (loopback TCP) | 100 | 27.84 | 3591.3 | 269.1 | 362.5 | 837.2 |
| SQLite IN-MEMORY INSERT | 200 | 10.04 | 19916.7 | 47.0 | 70.3 | 218.7 |
| Transactional Outbox Enqueue | 150 | 10.57 | 14185.8 | 65.3 | 105.8 | 173.1 |
| Durable Job Lifecycle (enqueue+claim+complete) | 100 | 61.09 | 1636.9 | 609.9 | 840.5 | 997.2 |
| Post-Quantum ML-DSA-44 (sign + verify) | 100 | 1095.24 | 91.3 | 7953.1 | 36210.2 | 43337.5 |
| Resilience Token-Bucket Rate Limiter | 500 | 0.22 | 2262443.4 | 0.4 | 0.4 | 0.5 |

## Sustained load profile

| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |
|---|---|---|---|---|---|---|---|---|---|---|---|
| HTTP GET /ping (sustained, concurrency 8) | 8 | 500 | 3000 | 43211 | 14402.3 | 475.0 | 810.4 | 1202.4 | 239 | 13.1 | 28 |

## Cold start

| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |
|---|---|---|---|---|
| Cold start (spawn → first HTTP response) | 3 | 2.80 | 2.86 | 3.62 |
