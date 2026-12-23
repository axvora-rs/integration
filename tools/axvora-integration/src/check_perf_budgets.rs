//! Check benchmark results against performance regression budgets.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::exit_code::ToolResult;

const EPSILON: f64 = 1e-9;

const HEADER_METRICS: &[(&str, &str)] = &[
    ("iterations", "iterations"),
    ("duration (ms)", "duration_ms"),
    ("throughput (ops/sec)", "throughput_ops_per_sec"),
    ("p50 (us)", "p50_us"),
    ("p95 (us)", "p95_us"),
    ("p99 (us)", "p99_us"),
];

const NAME_KEYS: &[&str] = &["operation", "name"];

#[derive(Debug, Clone)]
pub struct InputError(pub String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone)]
pub struct BudgetEntry {
    pub operation: String,
    pub metric: String,
    pub direction: String,
    pub baseline: f64,
    pub tolerance: f64,
    pub unit: String,
}

#[derive(Debug, Clone)]
pub struct Check {
    pub operation: String,
    pub metric: String,
    pub value: f64,
    pub baseline: f64,
    pub tolerance: f64,
    pub limit: f64,
    pub direction: String,
    pub unit: String,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub exit_code: u8,
    pub checks: Vec<Check>,
    pub regressions: Vec<Check>,
    pub operations: Vec<String>,
}

fn normalize_header(cell: &str) -> String {
    cell.replace(['\u{00b5}', '\u{03bc}'], "u")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn header_metric(column: &str) -> Option<&'static str> {
    HEADER_METRICS
        .iter()
        .find(|(header, _)| *header == column)
        .map(|(_, key)| *key)
}

pub fn parse_number(raw: &Value, where_: &str) -> Result<f64, InputError> {
    let value = match raw {
        Value::Bool(_) => {
            return Err(InputError(format!("{where_}: boolean is not a number")));
        }
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| InputError(format!("{where_}: {raw} is not a number")))?,
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() {
                return Err(InputError(format!("{where_}: empty value")));
            }
            text.parse::<f64>()
                .map_err(|_| InputError(format!("{where_}: {text:?} is not a number")))?
        }
        other => {
            return Err(InputError(format!("{where_}: unsupported value {other}")));
        }
    };
    if !value.is_finite() {
        return Err(InputError(format!("{where_}: {raw} is not finite")));
    }
    if value < 0.0 {
        return Err(InputError(format!("{where_}: {raw} is negative")));
    }
    Ok(value)
}

fn parse_number_str(raw: &str, where_: &str) -> Result<f64, InputError> {
    parse_number(&Value::String(raw.to_string()), where_)
}

fn parse_markdown(text: &str) -> Result<Vec<BTreeMap<String, Value>>, InputError> {
    let mut rows = Vec::new();
    let mut header: Option<Vec<String>> = None;
    for (lineno, line) in text.lines().enumerate() {
        let lineno = lineno + 1;
        let stripped = line.trim();
        if !stripped.starts_with('|') {
            header = None;
            continue;
        }
        let cells: Vec<String> = stripped
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        if cells.is_empty() {
            continue;
        }
        if cells
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
        {
            continue;
        }
        let normalized: Vec<String> = cells.iter().map(|c| normalize_header(c)).collect();
        if normalized.iter().any(|c| c == "operation") {
            header = Some(normalized);
            continue;
        }
        let Some(header) = header.as_ref() else {
            continue;
        };
        if cells.len() != header.len() {
            return Err(InputError(format!(
                "line {lineno}: {} cells but header has {}",
                cells.len(),
                header.len()
            )));
        }
        let mut row = BTreeMap::new();
        let mut name = String::new();
        for (column, cell) in header.iter().zip(cells.iter()) {
            if column == "operation" {
                name = cell.clone();
            } else if let Some(metric) = header_metric(column) {
                row.insert(
                    metric.to_string(),
                    Value::from(parse_number_str(cell, &format!("line {lineno} {column}"))?),
                );
            }
        }
        if name.is_empty() {
            return Err(InputError(format!(
                "line {lineno}: row without an operation name"
            )));
        }
        row.insert("name".into(), Value::String(name));
        rows.push(row);
    }
    Ok(rows)
}

fn record_to_row(record: &Value, where_: &str) -> Result<BTreeMap<String, Value>, InputError> {
    let object = record
        .as_object()
        .ok_or_else(|| InputError(format!("{where_}: expected an object, got {record}")))?;
    let mut name = None;
    for key in NAME_KEYS {
        if let Some(Value::String(s)) = object.get(*key) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                name = Some(trimmed.to_string());
                break;
            }
        }
    }
    let name =
        name.ok_or_else(|| InputError(format!("{where_}: record has no 'operation'/'name'")))?;
    let mut row = BTreeMap::new();
    row.insert("name".into(), Value::String(name.clone()));
    if let Some(metrics) = object.get("metrics") {
        if !metrics.is_object() {
            return Err(InputError(format!("{where_}: 'metrics' must be an object")));
        }
    }
    let metric_keys: Vec<&str> = HEADER_METRICS.iter().map(|(_, k)| *k).collect();
    for (key, value) in object {
        if NAME_KEYS.contains(&key.as_str()) || key == "metrics" {
            continue;
        }
        if metric_keys.contains(&key.as_str()) {
            row.insert(
                key.clone(),
                Value::from(parse_number(value, &format!("{where_} {name} {key}"))?),
            );
        }
    }
    if let Some(Value::Object(metrics)) = object.get("metrics") {
        for (key, value) in metrics {
            if !metric_keys.contains(&key.as_str()) {
                continue;
            }
            if row.contains_key(key) {
                return Err(InputError(format!(
                    "{where_} {name}: metric {key} given twice"
                )));
            }
            row.insert(
                key.clone(),
                Value::from(parse_number(value, &format!("{where_} {name} {key}"))?),
            );
        }
    }
    Ok(row)
}

pub fn parse_results(text: &str) -> Result<BTreeMap<String, BTreeMap<String, f64>>, InputError> {
    if text.trim().is_empty() {
        return Err(InputError("results are empty".into()));
    }
    let stripped = text.trim_start();
    let rows = if stripped.starts_with('[') || stripped.starts_with('{') {
        let document: Value =
            serde_json::from_str(text).map_err(|e| InputError(format!("invalid JSON: {e}")))?;
        let list = match document {
            Value::Object(map) => match map.get("results") {
                Some(Value::Array(arr)) => arr.clone(),
                _ => {
                    return Err(InputError(
                        "JSON results must be a list or {'results': [...]}".into(),
                    ));
                }
            },
            Value::Array(arr) => arr,
            _ => {
                return Err(InputError(
                    "JSON results must be a list or {'results': [...]}".into(),
                ));
            }
        };
        list.iter()
            .enumerate()
            .map(|(index, record)| record_to_row(record, &format!("record {index}")))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        parse_markdown(text)?
    };
    if rows.is_empty() {
        return Err(InputError("no benchmark rows found".into()));
    }

    let mut results: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for mut row in rows {
        let name = row
            .remove("name")
            .and_then(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .ok_or_else(|| InputError("row without name".into()))?;
        let mut metrics = BTreeMap::new();
        for (key, value) in row {
            let number = value
                .as_f64()
                .ok_or_else(|| InputError(format!("{name}: non-numeric {key}")))?;
            metrics.insert(key, number);
        }
        match results.get(&name) {
            None => {
                results.insert(name, metrics);
            }
            Some(existing) if existing == &metrics => {}
            Some(_) => {
                return Err(InputError(format!(
                    "ambiguous duplicate operation {name:?} with different values"
                )));
            }
        }
    }
    Ok(results)
}

pub fn load_budgets(path: &Path) -> Result<Vec<BudgetEntry>, InputError> {
    let text = fs::read_to_string(path)
        .map_err(|_| InputError(format!("budgets file not found: {}", path.display())))?;
    let document: Value = serde_json::from_str(&text)
        .map_err(|e| InputError(format!("budgets file is not valid JSON: {e}")))?;
    let budgets = document
        .get("budgets")
        .and_then(Value::as_array)
        .ok_or_else(|| InputError("budgets file must be an object with a 'budgets' list".into()))?;
    if budgets.is_empty() {
        return Err(InputError("budgets list is empty".into()));
    }
    let mut out = Vec::new();
    for (index, entry) in budgets.iter().enumerate() {
        let where_ = format!("budgets[{index}]");
        let object = entry
            .as_object()
            .ok_or_else(|| InputError(format!("{where_}: expected an object")))?;
        for key in ["operation", "metric", "direction", "baseline", "tolerance"] {
            if !object.contains_key(key) {
                return Err(InputError(format!("{where_}: missing {key:?}")));
            }
        }
        let direction = object["direction"].as_str().unwrap_or("").to_string();
        if direction != "higher_is_worse" && direction != "lower_is_worse" {
            return Err(InputError(format!(
                "{where_}: invalid direction {direction:?}"
            )));
        }
        let baseline = parse_number(&object["baseline"], &format!("{where_} baseline"))?;
        let tolerance = parse_number(&object["tolerance"], &format!("{where_} tolerance"))?;
        if baseline <= 0.0 {
            return Err(InputError(format!("{where_}: baseline must be positive")));
        }
        out.push(BudgetEntry {
            operation: object["operation"].as_str().unwrap_or("").to_string(),
            metric: object["metric"].as_str().unwrap_or("").to_string(),
            direction,
            baseline,
            tolerance,
            unit: object
                .get("unit")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(out)
}

pub fn threshold(entry: &BudgetEntry, baseline: f64) -> f64 {
    if entry.direction == "higher_is_worse" {
        baseline * (1.0 + entry.tolerance)
    } else {
        baseline / (1.0 + entry.tolerance)
    }
}

fn exceeds(entry: &BudgetEntry, value: f64, limit: f64) -> bool {
    if entry.direction == "higher_is_worse" {
        value > limit + EPSILON
    } else {
        value < limit - EPSILON
    }
}

pub fn evaluate(
    results_text: &str,
    budgets: &[BudgetEntry],
    baseline_text: Option<&str>,
) -> Result<Report, InputError> {
    let results = parse_results(results_text)?;
    let baseline_results = match baseline_text {
        Some(text) => Some(parse_results(text)?),
        None => None,
    };
    let mut checks = Vec::new();
    for entry in budgets {
        let where_ = format!("{} / {}", entry.operation, entry.metric);
        let row = results.get(&entry.operation).ok_or_else(|| {
            InputError(format!(
                "missing operation {:?} in results",
                entry.operation
            ))
        })?;
        let value = row.get(&entry.metric).copied().ok_or_else(|| {
            InputError(format!(
                "missing metric {:?} for {:?}",
                entry.metric, entry.operation
            ))
        })?;
        let baseline = if let Some(baseline_results) = &baseline_results {
            let baseline_row = baseline_results.get(&entry.operation).ok_or_else(|| {
                InputError(format!(
                    "missing operation {:?} in baseline results",
                    entry.operation
                ))
            })?;
            let baseline = baseline_row.get(&entry.metric).copied().ok_or_else(|| {
                InputError(format!(
                    "missing baseline metric {:?} for {:?}",
                    entry.metric, entry.operation
                ))
            })?;
            if baseline <= 0.0 {
                return Err(InputError(format!("baseline {where_} must be positive")));
            }
            baseline
        } else {
            entry.baseline
        };
        let limit = threshold(entry, baseline);
        let regressed = exceeds(entry, value, limit);
        checks.push(Check {
            operation: entry.operation.clone(),
            metric: entry.metric.clone(),
            value,
            baseline,
            tolerance: entry.tolerance,
            limit,
            direction: entry.direction.clone(),
            unit: entry.unit.clone(),
            status: if regressed {
                "REGRESSION".into()
            } else {
                "PASS".into()
            },
        });
    }
    let regressions: Vec<_> = checks
        .iter()
        .filter(|c| c.status == "REGRESSION")
        .cloned()
        .collect();
    let operations: Vec<_> = results.keys().cloned().collect();
    Ok(Report {
        exit_code: if regressions.is_empty() { 0 } else { 1 },
        checks,
        regressions,
        operations,
    })
}

pub fn format_report(report: &Report, as_json: bool) -> String {
    if as_json {
        let mut checks = Vec::new();
        for check in &report.checks {
            let mut map = Map::new();
            map.insert("operation".into(), Value::String(check.operation.clone()));
            map.insert("metric".into(), Value::String(check.metric.clone()));
            map.insert("value".into(), json_f64(check.value));
            map.insert("baseline".into(), json_f64(check.baseline));
            map.insert("tolerance".into(), json_f64(check.tolerance));
            map.insert("limit".into(), json_f64(check.limit));
            map.insert("direction".into(), Value::String(check.direction.clone()));
            map.insert("unit".into(), Value::String(check.unit.clone()));
            map.insert("status".into(), Value::String(check.status.clone()));
            checks.push(Value::Object(map));
        }
        let regressions: Vec<Value> = checks
            .iter()
            .filter(|c| c.get("status").and_then(Value::as_str) == Some("REGRESSION"))
            .cloned()
            .collect();
        let mut report_map = Map::new();
        report_map.insert("exit_code".into(), Value::from(report.exit_code));
        report_map.insert("checks".into(), Value::Array(checks));
        report_map.insert("regressions".into(), Value::Array(regressions));
        report_map.insert(
            "operations".into(),
            Value::Array(
                report
                    .operations
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
        return serde_json::to_string_pretty(&Value::Object(report_map))
            .unwrap_or_else(|_| "{}".into());
    }
    let mut lines = Vec::new();
    for check in &report.checks {
        let unit = if check.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", check.unit)
        };
        lines.push(format!(
            "{:<10} {} / {}: {:.4}{unit} (baseline {:.4}{unit}, tolerance {:.1}%, limit {:.4}{unit})",
            check.status,
            check.operation,
            check.metric,
            check.value,
            check.baseline,
            check.tolerance * 100.0,
            check.limit,
        ));
    }
    lines.push(String::new());
    if report.regressions.is_empty() {
        lines.push(format!(
            "OK: {} budgeted metric(s) within budget",
            report.checks.len()
        ));
    } else {
        lines.push(format!(
            "FAIL: {} regression(s) beyond the recorded tolerance",
            report.regressions.len()
        ));
    }
    lines.join("\n")
}

fn json_f64(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn render_markdown(results: &BTreeMap<String, BTreeMap<String, f64>>) -> String {
    let mut body = String::from(
        "# AXVORA Benchmark Results\n\n\
         | Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |\n\
         |---|---|---|---|---|---|---|\n",
    );
    for (name, row) in results {
        body.push_str(&format!(
            "| {name} | {} | {:.2} | {:.1} | {:.1} | {:.1} | {:.1} |\n",
            row.get("iterations").copied().unwrap_or(0.0) as i64,
            row.get("duration_ms").copied().unwrap_or(0.0),
            row.get("throughput_ops_per_sec").copied().unwrap_or(0.0),
            row.get("p50_us").copied().unwrap_or(0.0),
            row.get("p95_us").copied().unwrap_or(0.0),
            row.get("p99_us").copied().unwrap_or(0.0),
        ));
    }
    body
}

fn budget_values(budgets: &[BudgetEntry], scale: f64) -> BTreeMap<String, BTreeMap<String, f64>> {
    let mut results: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for entry in budgets {
        let value = if (scale - 1.0).abs() < f64::EPSILON {
            entry.baseline
        } else {
            let limit = threshold(entry, entry.baseline);
            let sign = if entry.direction == "higher_is_worse" {
                1.0
            } else {
                -1.0
            };
            entry.baseline + sign * (limit - entry.baseline) * scale
        };
        let row = results.entry(entry.operation.clone()).or_insert_with(|| {
            let mut defaults = BTreeMap::new();
            defaults.insert("iterations".into(), 100.0);
            defaults.insert("duration_ms".into(), 1.0);
            defaults.insert("throughput_ops_per_sec".into(), 1.0);
            defaults.insert("p50_us".into(), 1.0);
            defaults.insert("p95_us".into(), 1.0);
            defaults.insert("p99_us".into(), 1.0);
            defaults
        });
        row.insert(entry.metric.clone(), value);
        if matches!(entry.metric.as_str(), "p50_us" | "p95_us" | "p99_us")
            && (row.get("throughput_ops_per_sec").copied().unwrap_or(0.0) - 1.0).abs()
                < f64::EPSILON
        {
            row.insert(
                "throughput_ops_per_sec".into(),
                1_000_000.0 / value.max(1e-9),
            );
        }
    }
    results
}

fn run_self_test(budgets_path: &Path) -> ToolResult {
    let budgets = match load_budgets(budgets_path) {
        Ok(b) => b,
        Err(error) => return ToolResult::Usage(error.0),
    };
    let baseline_md = render_markdown(&budget_values(&budgets, 1.0));
    let noise_md = render_markdown(&budget_values(&budgets, 0.5));
    let regression_md = render_markdown(&budget_values(&budgets, 1.1));
    let first = &budgets[0];
    let regressed_op = &first.operation;
    let regressed_metric = &first.metric;
    let missing_md = baseline_md.replace(&format!("| {regressed_op} |"), "| removed-operation |");

    let rows: Vec<&str> = baseline_md
        .lines()
        .filter(|line| line.starts_with("| "))
        .collect();
    let header_cells: Vec<&str> = rows[0]
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect();
    let metric_header = match regressed_metric.as_str() {
        "p50_us" => "p50 (µs)",
        "p95_us" => "p95 (µs)",
        "p99_us" => "p99 (µs)",
        "throughput_ops_per_sec" => "Throughput (ops/sec)",
        other => other,
    };
    let metric_column = header_cells
        .iter()
        .position(|c| *c == metric_header)
        .unwrap_or(0);
    let target_row = rows
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| line.contains(regressed_op))
        .map(|(i, _)| i)
        .unwrap_or(1);
    let mut cells: Vec<String> = rows[target_row]
        .trim_matches('|')
        .split('|')
        .map(|c| c.to_string())
        .collect();
    cells[metric_column] = " not-a-number ".into();
    let mut corrupt_rows: Vec<String> = rows.iter().map(|s| (*s).to_string()).collect();
    corrupt_rows[target_row] = format!("|{}|", cells.join("|"));
    let malformed_md = format!("{}\n", corrupt_rows.join("\n"));

    let mut conflicting = rows[target_row]
        .trim_matches('|')
        .split('|')
        .map(|c| c.to_string())
        .collect::<Vec<_>>();
    conflicting[metric_column] = " 999999.0 ".into();
    let duplicate_md = format!("{baseline_md}|{}|\n", conflicting.join("|"));

    let cases: Vec<(&str, &str, Option<&str>, u8)> = vec![
        ("accepts recorded baseline", &baseline_md, None, 0),
        ("accepts noise within tolerance", &noise_md, None, 0),
        (
            "rejects regression beyond tolerance",
            &regression_md,
            None,
            1,
        ),
        ("rejects missing operation", &missing_md, None, 2),
        ("rejects malformed number", &malformed_md, None, 2),
        ("rejects ambiguous duplicate", &duplicate_md, None, 2),
        ("rejects empty input", "", None, 2),
        (
            "paired mode accepts identical runs",
            &baseline_md,
            Some(baseline_md.as_str()),
            0,
        ),
        (
            "paired mode rejects regression",
            &regression_md,
            Some(baseline_md.as_str()),
            1,
        ),
    ];

    let mut failures = 0;
    println!("Performance budget self-test");
    for (name, results_text, paired_text, expected) in &cases {
        let (actual, detail) = match evaluate(results_text, &budgets, *paired_text) {
            Ok(report) => (report.exit_code, String::new()),
            Err(error) => (2, format!(" ({error})")),
        };
        let status = if actual == *expected { "PASS" } else { "FAIL" };
        if actual != *expected {
            failures += 1;
        }
        println!("  {status}: {name}: expected exit {expected}, got {actual}{detail}");
    }
    if failures > 0 {
        ToolResult::Fail(format!("\nSelf-test FAILED: {failures} case(s)"))
    } else {
        ToolResult::Ok(format!("\nSelf-test passed: {} cases", cases.len()))
    }
}

fn default_budgets(integration_root: &Path) -> PathBuf {
    integration_root.join("benchmarks/budgets.json")
}

pub fn run(
    integration_root: &Path,
    budgets: Option<&Path>,
    results: Option<&Path>,
    baseline: Option<&Path>,
    json: bool,
    self_test: bool,
) -> ToolResult {
    let budgets_path = budgets
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_budgets(integration_root));
    if self_test {
        return run_self_test(&budgets_path);
    }
    let Some(results_path) = results else {
        return ToolResult::Usage("--results is required (or use --self-test)".into());
    };
    let budgets = match load_budgets(&budgets_path) {
        Ok(b) => b,
        Err(error) => return ToolResult::Usage(error.0),
    };
    let results_text = match fs::read_to_string(results_path) {
        Ok(text) => text,
        Err(_) => {
            return ToolResult::Usage(format!("{}: no such file", results_path.display()));
        }
    };
    let baseline_text = match baseline {
        Some(path) => match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(_) => {
                return ToolResult::Usage(format!("{}: no such file", path.display()));
            }
        },
        None => None,
    };
    match evaluate(&results_text, &budgets, baseline_text.as_deref()) {
        Ok(report) => {
            let formatted = format_report(&report, json);
            if report.exit_code == 0 {
                ToolResult::Ok(formatted)
            } else {
                // Print report on stdout like Python, then fail.
                println!("{formatted}");
                ToolResult::Fail(String::new())
            }
        }
        Err(error) => ToolResult::Usage(error.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        match run(&root, None, None, None, false, true) {
            ToolResult::Ok(_) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}
