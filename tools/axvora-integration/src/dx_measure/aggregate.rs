use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub fn utc_now() -> String {
    if let Ok(output) = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%S+00:00"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                return text;
            }
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

pub fn sha256_file(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(format!("{:x}", hasher.finalize()))
}

fn capture(command: &[&str], timeout_hint_ignored: f64) -> Option<String> {
    let _ = timeout_hint_ignored;
    let (program, args) = command.split_first()?;
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !stdout.is_empty() {
        Some(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            None
        } else {
            Some(stderr)
        }
    }
}

pub fn hardware_info() -> Value {
    let mut info = Map::new();
    info.insert(
        "machine".into(),
        Value::String(std::env::consts::ARCH.into()),
    );
    info.insert("system".into(), Value::String(std::env::consts::OS.into()));
    let release = capture(&["uname", "-r"], 30.0).unwrap_or_default();
    info.insert("release".into(), Value::String(release.clone()));
    info.insert(
        "python_platform".into(),
        Value::String(format!(
            "{}-{}-{}",
            std::env::consts::OS,
            release,
            std::env::consts::ARCH
        )),
    );
    if cfg!(target_os = "macos") {
        info.insert(
            "cpu".into(),
            capture(&["sysctl", "-n", "machdep.cpu.brand_string"], 30.0)
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        if let Some(cpus) = capture(&["sysctl", "-n", "hw.ncpu"], 30.0) {
            if let Ok(n) = cpus.parse::<u64>() {
                info.insert("logical_cpus".into(), Value::from(n));
            }
        }
        if let Some(memory) = capture(&["sysctl", "-n", "hw.memsize"], 30.0) {
            if let Ok(bytes) = memory.parse::<u64>() {
                let gib = (bytes as f64 / 1024.0_f64.powi(3) * 10.0).round() / 10.0;
                info.insert("memory_gib".into(), json_f64(gib));
            }
        }
    } else {
        info.insert(
            "cpu".into(),
            capture(&["uname", "-m"], 30.0)
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        if let Ok(n) = std::thread::available_parallelism() {
            info.insert("logical_cpus".into(), Value::from(n.get() as u64));
        }
        if let Ok(text) = fs::read_to_string("/proc/meminfo") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<f64>().ok())
                    {
                        let gib = ((kb / 1024.0 / 1024.0) * 10.0).round() / 10.0;
                        info.insert("memory_gib".into(), json_f64(gib));
                    }
                    break;
                }
            }
        }
    }
    Value::Object(info)
}

pub fn tool_versions(axvora: Option<&Path>) -> Value {
    let mut versions = Map::new();
    let commands: &[(&str, &[&str])] = &[
        ("rustc", &["rustc", "--version"]),
        ("cargo", &["cargo", "--version"]),
        ("docker", &["docker", "--version"]),
        ("docker_compose", &["docker", "compose", "version"]),
        ("git", &["git", "--version"]),
    ];
    for (name, command) in commands {
        if let Some(output) = capture(command, 30.0) {
            let first = output.lines().next().unwrap_or(&output).to_string();
            versions.insert((*name).into(), Value::String(first));
        }
    }
    if let Some(python) = capture(&["python3", "--version"], 30.0) {
        versions.insert(
            "python".into(),
            Value::String(python.lines().next().unwrap_or(&python).to_string()),
        );
    }
    if let Some(path) = axvora {
        let mut cli = Map::new();
        cli.insert("path".into(), Value::String(path.display().to_string()));
        cli.insert(
            "sha256".into(),
            sha256_file(path).map(Value::String).unwrap_or(Value::Null),
        );
        cli.insert(
            "bytes".into(),
            fs::metadata(path)
                .ok()
                .map(|m| Value::from(m.len()))
                .unwrap_or(Value::Null),
        );
        versions.insert("axvora_cli".into(), Value::Object(cli));
    }
    Value::Object(versions)
}

fn json_f64(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

pub fn aggregate(values: &[f64]) -> Result<Value, String> {
    if values.is_empty() {
        return Err("cannot aggregate an empty sample".into());
    }
    let mut ordered = values.to_vec();
    ordered.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = ordered.len();
    let median = if count % 2 == 1 {
        ordered[count / 2]
    } else {
        (ordered[count / 2 - 1] + ordered[count / 2]) / 2.0
    };
    Ok(serde_json::json!({
        "count": count,
        "min": round3(ordered[0]),
        "median": round3(median),
        "max": round3(ordered[count - 1]),
        "values": values.iter().map(|v| round3(*v)).collect::<Vec<_>>(),
    }))
}

pub fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

pub fn aggregate_runs(runs: &[Value]) -> Value {
    let mut samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for run in runs {
        for record in run
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let operation = record
                .get("operation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(duration) = record.get("duration_ms").and_then(Value::as_f64) {
                samples.entry(operation).or_default().push(duration);
            }
        }
    }
    let mut out = Map::new();
    for (operation, values) in samples {
        if let Ok(stats) = aggregate(&values) {
            out.insert(operation, stats);
        }
    }
    Value::Object(out)
}

pub fn target_report(runs: &[Value], targets: &BTreeMap<String, u64>) -> Value {
    let mut report = Map::new();
    let app_limit = targets
        .get("time_to_first_app_seconds")
        .copied()
        .unwrap_or(300);
    let deploy_limit = targets
        .get("time_to_first_deployment_seconds")
        .copied()
        .unwrap_or(900);
    let app_totals: Vec<f64> = runs
        .iter()
        .filter(|run| {
            run.get("mode").and_then(Value::as_str) == Some("app")
                && run.get("success").and_then(Value::as_bool) == Some(true)
        })
        .filter_map(|run| {
            run.get("stages")
                .and_then(|s| s.get("total_seconds"))
                .and_then(Value::as_f64)
        })
        .collect();
    let deploy_totals: Vec<f64> = runs
        .iter()
        .filter(|run| {
            run.get("mode").and_then(Value::as_str) == Some("deploy")
                && run.get("success").and_then(Value::as_bool) == Some(true)
        })
        .filter_map(|run| {
            run.get("stages")
                .and_then(|s| s.get("total_seconds"))
                .and_then(Value::as_f64)
        })
        .collect();
    if let Some(worst) = app_totals.iter().cloned().reduce(f64::max) {
        report.insert(
            "time_to_first_app".into(),
            serde_json::json!({
                "limit_seconds": app_limit,
                "worst_measured_seconds": worst,
                "pass": worst <= app_limit as f64,
            }),
        );
    }
    if let Some(worst) = deploy_totals.iter().cloned().reduce(f64::max) {
        report.insert(
            "time_to_first_deployment".into(),
            serde_json::json!({
                "limit_seconds": deploy_limit,
                "worst_measured_seconds": worst,
                "pass": worst <= deploy_limit as f64,
            }),
        );
    }
    Value::Object(report)
}

fn round_up_tolerance(value: f64) -> f64 {
    (value * 1000.0).ceil() / 1000.0
}

pub fn derive_budgets(
    aggregates: &Value,
    hardware_id: &str,
    targets: &BTreeMap<String, u64>,
    existing: Option<&Value>,
) -> Value {
    let mut entries = Vec::new();
    let mut excluded = Vec::new();
    let mut prior: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    if let Some(existing) = existing {
        for entry in existing
            .get("budgets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if entry.get("metric").and_then(Value::as_str) == Some("duration_ms") {
                if let Some(observed) = entry.get("observed").and_then(Value::as_array) {
                    let values: Vec<f64> = observed.iter().filter_map(Value::as_f64).collect();
                    if let Some(op) = entry.get("operation").and_then(Value::as_str) {
                        prior.insert(op.to_string(), values);
                    }
                }
            }
        }
    }
    for (operation, stats) in aggregates.as_object().into_iter().flatten() {
        let mut values = prior.get(operation).cloned().unwrap_or_default();
        if let Some(obs) = stats.get("values").and_then(Value::as_array) {
            values.extend(obs.iter().filter_map(Value::as_f64));
        }
        let best = values.iter().cloned().fold(f64::INFINITY, f64::min);
        let worst = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        if worst <= best {
            excluded.push(serde_json::json!({
                "operation": operation,
                "metrics": ["duration_ms"],
                "reason": "zero observed spread; no tolerance can be derived from evidence",
            }));
            continue;
        }
        entries.push(serde_json::json!({
            "operation": operation,
            "metric": "duration_ms",
            "unit": "ms",
            "direction": "higher_is_worse",
            "observed": values.iter().map(|v| round3(*v)).collect::<Vec<_>>(),
            "baseline": round3(best),
            "tolerance": round_up_tolerance(worst / best - 1.0),
            "hardware": hardware_id,
        }));
    }
    if let Some(existing) = existing {
        let known: std::collections::BTreeSet<_> = entries
            .iter()
            .filter_map(|e| {
                e.get("operation")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        for entry in existing
            .get("budgets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(op) = entry.get("operation").and_then(Value::as_str) {
                if !known.contains(op) {
                    entries.push(entry.clone());
                }
            }
        }
    }
    serde_json::json!({
        "schema": 1,
        "requirement": ["V-DX-13", "V-DX-14"],
        "description": "DX regression budgets derived from recorded dx-measure runs. baseline is the best observed value and tolerance is the observed run-to-run spread rounded up, so the threshold is the worst observed run. A fresh run is a regression only when it is worse than anything already recorded on this hardware.",
        "targets_seconds": targets.iter().map(|(k,v)| (k.clone(), Value::from(*v))).collect::<Map<String, Value>>(),
        "hardware_id": hardware_id,
        "budgets": entries,
        "excluded": excluded,
    })
}

pub fn build_document(
    mode: &str,
    run: u32,
    _axvora: Option<&Path>,
    hardware: &Value,
    tools: &Value,
    measurement: &Value,
    targets: &BTreeMap<String, u64>,
) -> Value {
    let mut doc = Map::new();
    doc.insert("schema".into(), Value::from(1u64));
    doc.insert("kind".into(), Value::String("axvora-dx-measurement".into()));
    doc.insert("generated_at".into(), Value::String(utc_now()));
    doc.insert("mode".into(), Value::String(mode.into()));
    doc.insert("run".into(), Value::from(run));
    doc.insert("hardware".into(), hardware.clone());
    doc.insert("tools".into(), tools.clone());
    doc.insert(
        "targets_seconds".into(),
        Value::Object(
            targets
                .iter()
                .map(|(k, v)| (k.clone(), Value::from(*v)))
                .collect(),
        ),
    );
    if let Some(object) = measurement.as_object() {
        for (key, value) in object {
            doc.insert(key.clone(), value.clone());
        }
    }
    Value::Object(doc)
}
