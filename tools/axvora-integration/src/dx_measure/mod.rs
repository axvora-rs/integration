//! Reproducible AXVORA developer-experience measurements.

mod aggregate;
mod measure;
mod selftest;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tempfile::TempDir;

use crate::check_perf_budgets;
use crate::exit_code::ToolResult;

use aggregate::{
    aggregate_runs, build_document, derive_budgets, hardware_info, target_report, tool_versions,
    utc_now,
};
use measure::{MeasurementError, measure_app, measure_deploy, measure_tasks};

const SCHEMA: u64 = 1;
const KIND: &str = "axvora-dx-measurement";

fn default_targets() -> BTreeMap<String, u64> {
    let mut map = BTreeMap::new();
    map.insert("time_to_first_app_seconds".into(), 300);
    map.insert("time_to_first_deployment_seconds".into(), 900);
    map
}

fn resolve_default(base: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn resolve_axvora(explicit: Option<&Path>, ecosystem_root: &Path) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        let path = path.to_path_buf();
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!("axvora CLI is not a file: {}", path.display()));
    }
    if let Ok(env_path) = env::var("AXVORA_CLI") {
        let path = PathBuf::from(env_path);
        if path.is_file() {
            return Ok(path);
        }
    }
    let candidate = ecosystem_root.join("axvora/target/debug/axvora");
    if candidate.is_file() {
        return Ok(candidate);
    }
    which_bin("axvora")
        .ok_or_else(|| "no axvora CLI found; pass --axvora or set AXVORA_CLI".to_string())
}

fn which_bin(name: &str) -> Option<PathBuf> {
    let output = Command::new("which").arg(name).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

pub struct DxArgs<'a> {
    pub axvora: Option<&'a Path>,
    pub mode: &'a str,
    pub runs: u32,
    pub timeout: f64,
    pub work_dir: Option<&'a Path>,
    pub keep: bool,
    pub no_cache: bool,
    pub stack_dir: Option<&'a Path>,
    pub tasks_file: Option<&'a Path>,
    pub json_out: Option<&'a Path>,
    pub budgets: Option<&'a Path>,
    pub derive_budgets: Option<&'a Path>,
    pub self_test: bool,
}

pub fn run(integration_root: &Path, ecosystem_root: &Path, args: DxArgs<'_>) -> ToolResult {
    if args.self_test {
        return selftest::run();
    }
    if args.runs < 1 {
        return ToolResult::Usage("--runs must be at least 1".into());
    }
    let axvora = match resolve_axvora(args.axvora, ecosystem_root) {
        Ok(path) => path,
        Err(error) => return ToolResult::Usage(error),
    };
    let stack_dir = resolve_default(
        integration_root,
        args.stack_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "examples/postgres-app".into())
            .as_str(),
    );
    let tasks_file = resolve_default(
        integration_root,
        args.tasks_file
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "benchmarks/dx_tasks.json".into())
            .as_str(),
    );

    let stamp = utc_now().replace([':', '-'], "").replace("+00:00", "Z");
    let stamp = if let Some(t) = stamp.split('T').next() {
        // Prefer compact UTC stamp similar to Python.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = t;
        format_stamp(now)
    } else {
        stamp
    };

    let owned_temp: Option<TempDir>;
    let work_root = if let Some(dir) = args.work_dir {
        owned_temp = None;
        let path = dir.to_path_buf();
        if let Err(e) = fs::create_dir_all(&path) {
            return ToolResult::Fail(format!("work-dir: {e}"));
        }
        path
    } else {
        match TempDir::with_prefix(format!("axvora-dx-{stamp}-")) {
            Ok(dir) => {
                let path = dir.path().to_path_buf();
                owned_temp = Some(dir);
                path
            }
            Err(e) => return ToolResult::Fail(format!("tempdir: {e}")),
        }
    };
    let run_dir = work_root.join(format!("runs-{stamp}"));
    if let Err(e) = fs::create_dir_all(&run_dir) {
        return ToolResult::Fail(e.to_string());
    }

    let hardware = hardware_info();
    let tools = tool_versions(Some(&axvora));
    let targets = default_targets();
    let modes: Vec<&str> = if args.mode == "all" {
        vec!["app", "tasks", "deploy"]
    } else {
        vec![args.mode]
    };
    let mut documents: Vec<Value> = Vec::new();
    let mut exit_code: u8 = 0;

    for run in 1..=args.runs {
        for mode in &modes {
            eprintln!("[run {run}/{}] {mode}", args.runs);
            let measurement = match *mode {
                "app" => measure_app(&axvora, &run_dir, run, args.timeout, args.keep),
                "tasks" => {
                    measure_tasks(&axvora, &run_dir, run, args.timeout, args.keep, &tasks_file)
                }
                _ => measure_deploy(
                    &run_dir,
                    run,
                    args.timeout,
                    args.keep,
                    &stack_dir,
                    args.no_cache,
                ),
            };
            let measurement = match measurement {
                Ok(value) => value,
                Err(MeasurementError(message)) => {
                    exit_code = 1;
                    serde_json::json!({
                        "mode": mode,
                        "run": run,
                        "success": false,
                        "error": message,
                        "results": [],
                    })
                }
            };
            let document = build_document(
                mode,
                run,
                Some(&axvora),
                &hardware,
                &tools,
                &measurement,
                &targets,
            );
            if document.get("success").and_then(Value::as_bool) != Some(true) {
                exit_code = 1;
            }
            let raw_path = run_dir.join(format!("{mode}-{run}.json"));
            let _ = fs::write(
                &raw_path,
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&document).unwrap_or_default()
                ),
            );
            documents.push(document);
        }
    }

    let aggregates = aggregate_runs(&documents);
    let mut summary = Map::new();
    summary.insert("schema".into(), Value::from(SCHEMA));
    summary.insert("kind".into(), Value::String(format!("{KIND}-summary")));
    summary.insert("generated_at".into(), Value::String(utc_now()));
    summary.insert("hardware".into(), hardware.clone());
    summary.insert("tools".into(), tools.clone());
    summary.insert(
        "targets_seconds".into(),
        Value::Object(
            targets
                .iter()
                .map(|(k, v)| (k.clone(), Value::from(*v)))
                .collect(),
        ),
    );
    summary.insert("runs".into(), Value::Array(documents.clone()));
    summary.insert("aggregates".into(), aggregates.clone());
    summary.insert("targets".into(), target_report(&documents, &targets));
    let results: Vec<Value> = aggregates
        .as_object()
        .into_iter()
        .flatten()
        .map(|(operation, stats)| {
            serde_json::json!({
                "operation": operation,
                "duration_ms": stats.get("median").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    summary.insert("results".into(), Value::Array(results));
    let summary = Value::Object(summary);

    if let Some(output) = args.json_out {
        if let Some(parent) = output.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(
            output,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&summary).unwrap_or_default()
            ),
        ) {
            return ToolResult::Fail(format!("json-out: {e}"));
        }
        eprintln!("summary: {}", output.display());
    }

    if let Some(budget_path) = args.derive_budgets {
        let existing = fs::read_to_string(budget_path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let hardware_id = format!(
            "{}-{}-{}",
            hardware
                .get("cpu")
                .and_then(Value::as_str)
                .unwrap_or("unknown"),
            hardware.get("system").and_then(Value::as_str).unwrap_or(""),
            hardware
                .get("release")
                .and_then(Value::as_str)
                .unwrap_or("")
        )
        .replace(' ', "-")
        .to_lowercase();
        let budget = derive_budgets(&aggregates, &hardware_id, &targets, existing.as_ref());
        if let Some(parent) = budget_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(
            budget_path,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&budget).unwrap_or_default()
            ),
        ) {
            return ToolResult::Fail(format!("derive-budgets: {e}"));
        }
        eprintln!("budgets: {}", budget_path.display());
    }

    if let Some(budgets_path) = args.budgets {
        match check_perf_budgets::load_budgets(budgets_path) {
            Ok(budgets) => {
                for document in &documents {
                    if document
                        .get("results")
                        .and_then(Value::as_array)
                        .map(|a| a.is_empty())
                        .unwrap_or(true)
                    {
                        continue;
                    }
                    let text = document.to_string();
                    let measured = match check_perf_budgets::parse_results(&text) {
                        Ok(r) => r,
                        Err(e) => {
                            eprintln!("budget check error: {e}");
                            exit_code = 2;
                            continue;
                        }
                    };
                    let applicable: Vec<_> = budgets
                        .iter()
                        .filter(|entry| measured.contains_key(&entry.operation))
                        .cloned()
                        .collect();
                    if applicable.is_empty() {
                        continue;
                    }
                    match check_perf_budgets::evaluate(&text, &applicable, None) {
                        Ok(report) => {
                            println!("{}", check_perf_budgets::format_report(&report, false));
                            if report.exit_code != 0 {
                                exit_code = 1;
                            }
                        }
                        Err(e) => {
                            eprintln!("budget check error: {e}");
                            exit_code = 2;
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("budget check error: {e}");
                exit_code = 2;
            }
        }
    }

    // Drop owned temp unless keep was requested.
    if args.keep {
        std::mem::forget(owned_temp);
    } else if let Some(temp) = owned_temp {
        let _ = temp.close();
    } else if !args.keep {
        let _ = fs::remove_dir_all(&work_root);
    }

    match exit_code {
        0 => ToolResult::Ok(String::new()),
        2 => ToolResult::Usage(String::new()),
        _ => ToolResult::Fail(String::new()),
    }
}

fn format_stamp(secs: u64) -> String {
    // Compact fallback; prefer chrono-less UTC via `date` when available.
    if let Ok(output) = Command::new("date")
        .args(["-u", "+%Y%m%dT%H%M%SZ"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                return text;
            }
        }
    }
    format!("t{secs}")
}
