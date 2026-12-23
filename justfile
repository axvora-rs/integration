set shell := ["bash", "-euo", "pipefail", "-c"]

fmt-check:
    cargo fmt --all -- --check
check:
    cargo check --workspace --all-targets
check-all:
    cargo check --workspace --all-targets --all-features
test:
    cargo test --workspace --all-features
clippy:
    cargo clippy --workspace --all-targets -- -D warnings
docs:
    cargo doc --workspace --all-features --no-deps

# Compile and run the minimal, modular and hybrid topology examples
examples-check:
    cargo test -p example-minimal -p example-modular-monolith -p example-hybrid

# Verify versioned CLI scaffold templates against the embedded CLI source
templates-check:
    python3 scripts/check_templates.py --self-test
    python3 scripts/check_templates.py

# Run the smoke benchmark; writes docs/benchmarks/results.md
perf-bench:
    cargo run --locked -p axvora-benchmarks

# Prove the budget checker, then check the latest smoke benchmark results if present
perf-budgets:
    python3 scripts/check_perf_budgets.py --self-test
    @if [ -f docs/benchmarks/results.md ]; then \
        python3 scripts/check_perf_budgets.py --results docs/benchmarks/results.md; \
    else \
        echo "no docs/benchmarks/results.md yet; run 'just perf-bench' first"; \
    fi

# Measure first-project, scripted task and first-deploy times, then refresh budgets
dx-measure:
    python3 scripts/dx_measure.py --mode all --runs 3 \
        --json-out docs/benchmarks/dx-results.json \
        --derive-budgets benchmarks/dx_budgets.json

# Prove the DX harness, then check the recorded results against the DX budgets
dx-budgets:
    python3 scripts/dx_measure.py --self-test
    python3 scripts/check_perf_budgets.py --budgets benchmarks/dx_budgets.json \
        --results docs/benchmarks/dx-results.json

# Generate CycloneDX SBOMs for every AXVORA repo; artifacts in gitignored target/sbom
sbom:
    bash scripts/generate-sboms.sh

# Prove the SBOM checker, then validate the generated artifacts if present
sbom-check:
    python3 scripts/check_sbom.py --self-test
    @if [ -d target/sbom ]; then \
        python3 scripts/check_sbom.py target/sbom; \
    else \
        echo "no target/sbom yet; run 'just sbom' first"; \
    fi

# Prove the provider registry checker, then require coverage and run the local contract suites
provider-contracts:
    python3 scripts/check_provider_contracts.py --self-test
    python3 scripts/check_provider_contracts.py
    cargo test -p axvora-contracts

# Prove the run comparator; pass --first/--second results files to compare recorded runs
perf-repro:
    python3 scripts/compare_benchmark_runs.py --self-test
