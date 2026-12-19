# Criterion benchmarks

Run the statistical benchmarks from the integration workspace:

```sh
cargo bench --locked -p axvora-benchmarks --bench performance
```

The suite measures the in-memory rate limiter, ML-DSA-44 signing plus
verification, and a constant-size single-row upsert in an in-memory SQLite
database. Criterion performs warmup and repeated sampling, then stores reports
under `target/criterion/`.
The existing `cargo run -p axvora-benchmarks` command remains a quick smoke
benchmark and writes `docs/benchmarks/results.md`.

For meaningful comparisons, run on the same machine with the same power and
load conditions. Record `rustc -vV`, `cargo --version`, `uname -a`, and the CPU
model alongside the Criterion output. Compare Criterion baselines from the same
host; these measurements are not production capacity or service-level
guarantees.
