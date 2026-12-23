set shell := ["bash", "-euo", "pipefail", "-c"]

tools := "cargo run --locked -p axvora-integration-tools --"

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
    {{tools}} check-templates --self-test
    {{tools}} check-templates

# Run the smoke benchmark; writes docs/benchmarks/results.md
perf-bench:
    cargo run --locked -p axvora-benchmarks

# Prove the budget checker, then check the latest smoke benchmark results if present
perf-budgets:
    {{tools}} check-perf-budgets --self-test
    @if [ -f docs/benchmarks/results.md ]; then \
        {{tools}} check-perf-budgets --results docs/benchmarks/results.md; \
    else \
        echo "no docs/benchmarks/results.md yet; run 'just perf-bench' first"; \
    fi

# Measure first-project, scripted task and first-deploy times, then refresh budgets
dx-measure:
    {{tools}} dx-measure --mode all --runs 3 \
        --json-out docs/benchmarks/dx-results.json \
        --derive-budgets benchmarks/dx_budgets.json

# Prove the DX harness, then check the recorded results against the DX budgets
dx-budgets:
    {{tools}} dx-measure --self-test
    {{tools}} check-perf-budgets --budgets benchmarks/dx_budgets.json \
        --results docs/benchmarks/dx-results.json

# Generate CycloneDX SBOMs for every AXVORA repo; artifacts in gitignored target/sbom
sbom:
    bash scripts/generate-sboms.sh

# Prove the SBOM checker, then validate the generated artifacts if present
sbom-check:
    {{tools}} check-sbom --self-test
    @if [ -d target/sbom ]; then \
        {{tools}} check-sbom target/sbom; \
    else \
        echo "no target/sbom yet; run 'just sbom' first"; \
    fi

# Prove the provider registry checker, then require coverage and run the local contract suites
provider-contracts:
    {{tools}} check-provider-contracts --self-test
    {{tools}} check-provider-contracts
    cargo test -p axvora-contracts

# Prove the run comparator; pass --first/--second results files to compare recorded runs
perf-repro:
    {{tools}} compare-benchmark-runs --self-test
