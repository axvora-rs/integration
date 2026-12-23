//! AXVORA integration tooling — budgets, SBOM, templates, DX, provider contracts.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod check_perf_budgets;
mod check_provider_contracts;
mod check_sbom;
mod check_templates;
mod compare_benchmark_runs;
mod dx_measure;
mod exit_code;
mod sbom_lock_check;
mod snapshot;

use exit_code::ToolResult;

#[derive(Parser, Debug)]
#[command(
    name = "axvora-integration-tools",
    version,
    about = "AXVORA integration tooling (budgets, SBOM, templates, DX, provider contracts)"
)]
struct Cli {
    /// Integration repository root (defaults to current directory).
    #[arg(long, global = true)]
    root: Option<PathBuf>,

    /// Ecosystem root containing sibling checkouts (defaults to parent of --root).
    #[arg(long, global = true)]
    ecosystem_root: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Check benchmark results against regression budgets.
    CheckPerfBudgets {
        #[arg(long)]
        budgets: Option<PathBuf>,
        #[arg(long)]
        results: Option<PathBuf>,
        #[arg(long)]
        baseline: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        self_test: bool,
    },
    /// Compare benchmark runs for reproducibility.
    CompareBenchmarkRuns {
        #[arg(long)]
        first: Option<PathBuf>,
        #[arg(long)]
        second: Option<PathBuf>,
        #[arg(long, num_args = 1..)]
        runs: Vec<PathBuf>,
        #[arg(long)]
        budgets: Option<PathBuf>,
        #[arg(long, default_value_t = 1.0)]
        default_tolerance: f64,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        self_test: bool,
    },
    /// Structurally validate CycloneDX SBOM documents.
    #[command(name = "check-sbom", alias = "sbom-bom-check")]
    CheckSbom {
        path: Option<PathBuf>,
        #[arg(long)]
        self_test: bool,
    },
    /// Compare Cargo.lock before/after SBOM generation (allows patch.unused shrink).
    #[command(name = "sbom-lock-check")]
    SbomLockCheck {
        #[arg(long)]
        before: Option<PathBuf>,
        #[arg(long, default_value = "Cargo.lock")]
        after: PathBuf,
        #[arg(long)]
        self_test: bool,
    },
    /// Verify versioned CLI scaffold templates.
    CheckTemplates {
        #[arg(long)]
        cli_root: Option<PathBuf>,
        #[arg(long)]
        templates: Option<PathBuf>,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        update: bool,
        #[arg(long)]
        self_test: bool,
    },
    /// Fail-closed provider contract coverage.
    CheckProviderContracts {
        #[arg(long)]
        registry: Option<PathBuf>,
        #[arg(long)]
        list: bool,
        #[arg(long)]
        verbose: bool,
        #[arg(long)]
        self_test: bool,
    },
    /// Developer-experience measurement harness.
    DxMeasure {
        #[arg(long)]
        axvora: Option<PathBuf>,
        #[arg(long, default_value = "app")]
        mode: String,
        #[arg(long, default_value_t = 1)]
        runs: u32,
        #[arg(long, default_value_t = 900.0)]
        timeout: f64,
        #[arg(long)]
        work_dir: Option<PathBuf>,
        #[arg(long)]
        keep: bool,
        #[arg(long)]
        no_cache: bool,
        #[arg(long)]
        stack_dir: Option<PathBuf>,
        #[arg(long)]
        tasks_file: Option<PathBuf>,
        #[arg(long)]
        json_out: Option<PathBuf>,
        #[arg(long)]
        budgets: Option<PathBuf>,
        #[arg(long)]
        derive_budgets: Option<PathBuf>,
        #[arg(long)]
        self_test: bool,
    },
    /// Resolve ecosystem snapshot SHAs to GitHub Actions outputs.
    #[command(name = "snapshot-resolve")]
    SnapshotResolve {
        /// Snapshot JSON path (default: .github/ecosystem-snapshot.json under --root).
        #[arg(long)]
        snapshot: Option<PathBuf>,
        /// Append `repo=sha` lines to this GitHub Actions output file.
        #[arg(long)]
        github_output: Option<PathBuf>,
        #[arg(long)]
        self_test: bool,
    },
    /// Verify Cargo.toml git rev pins match the ecosystem snapshot.
    #[command(name = "snapshot-verify-pins")]
    SnapshotVerifyPins {
        /// Snapshot JSON path (default: .github/ecosystem-snapshot.json under --root).
        #[arg(long)]
        snapshot: Option<PathBuf>,
        /// Cargo.toml paths to check (repeatable).
        #[arg(long = "manifest", num_args = 1..)]
        manifests: Vec<PathBuf>,
        /// Skip verification (explicit workflow snapshot override).
        #[arg(long)]
        skip: bool,
        #[arg(long)]
        self_test: bool,
    },
}

fn main() -> ExitCode {
    run().into_exit()
}

fn run() -> ToolResult {
    let cli = Cli::parse();
    let cwd = match std::env::current_dir() {
        Ok(path) => path,
        Err(e) => return ToolResult::Usage(format!("cannot resolve cwd: {e}")),
    };
    let integration_root = cli.root.clone().unwrap_or(cwd);
    let integration_root = match integration_root.canonicalize() {
        Ok(path) => path,
        Err(e) => {
            return ToolResult::Usage(format!(
                "cannot resolve --root {}: {e}",
                integration_root.display()
            ));
        }
    };
    let ecosystem_root = match cli.ecosystem_root {
        Some(path) => match path.canonicalize() {
            Ok(p) => p,
            Err(e) => {
                return ToolResult::Usage(format!("cannot resolve --ecosystem-root: {e}"));
            }
        },
        None => integration_root
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| integration_root.clone()),
    };

    match cli.command {
        Commands::CheckPerfBudgets {
            budgets,
            results,
            baseline,
            json,
            self_test,
        } => check_perf_budgets::run(
            &integration_root,
            budgets.as_deref(),
            results.as_deref(),
            baseline.as_deref(),
            json,
            self_test,
        ),
        Commands::CompareBenchmarkRuns {
            first,
            second,
            runs,
            budgets,
            default_tolerance,
            json,
            self_test,
        } => compare_benchmark_runs::run(
            &integration_root,
            first.as_deref(),
            second.as_deref(),
            &runs,
            budgets.as_deref(),
            default_tolerance,
            json,
            self_test,
        ),
        Commands::CheckSbom { path, self_test } => check_sbom::run(path.as_deref(), self_test),
        Commands::SbomLockCheck {
            before,
            after,
            self_test,
        } => sbom_lock_check::run(before.as_deref(), Some(after.as_path()), self_test),
        Commands::CheckTemplates {
            cli_root,
            templates,
            manifest,
            update,
            self_test,
        } => check_templates::run(
            &integration_root,
            &ecosystem_root,
            cli_root.as_deref(),
            templates.as_deref(),
            manifest.as_deref(),
            update,
            self_test,
        ),
        Commands::CheckProviderContracts {
            registry,
            list,
            verbose,
            self_test,
        } => check_provider_contracts::run(
            &ecosystem_root,
            &integration_root,
            registry.as_deref(),
            list,
            verbose,
            self_test,
        ),
        Commands::DxMeasure {
            axvora,
            mode,
            runs,
            timeout,
            work_dir,
            keep,
            no_cache,
            stack_dir,
            tasks_file,
            json_out,
            budgets,
            derive_budgets,
            self_test,
        } => dx_measure::run(
            &integration_root,
            &ecosystem_root,
            dx_measure::DxArgs {
                axvora: axvora.as_deref(),
                mode: &mode,
                runs,
                timeout,
                work_dir: work_dir.as_deref(),
                keep,
                no_cache,
                stack_dir: stack_dir.as_deref(),
                tasks_file: tasks_file.as_deref(),
                json_out: json_out.as_deref(),
                budgets: budgets.as_deref(),
                derive_budgets: derive_budgets.as_deref(),
                self_test,
            },
        ),
        Commands::SnapshotResolve {
            snapshot,
            github_output,
            self_test,
        } => {
            let snapshot_path = snapshot
                .unwrap_or_else(|| integration_root.join(".github/ecosystem-snapshot.json"));
            snapshot::resolve(&snapshot_path, github_output.as_deref(), self_test)
        }
        Commands::SnapshotVerifyPins {
            snapshot,
            manifests,
            skip,
            self_test,
        } => {
            let snapshot_path = snapshot
                .unwrap_or_else(|| integration_root.join(".github/ecosystem-snapshot.json"));
            let manifest_paths = if manifests.is_empty() {
                vec![
                    integration_root.join("Cargo.toml"),
                    ecosystem_root.join(".ecosystem/axvora/Cargo.toml"),
                ]
            } else {
                manifests
            };
            snapshot::verify_pins(&snapshot_path, &manifest_paths, skip, self_test)
        }
    }
}
