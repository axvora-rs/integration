//! Compare AXVORA benchmark runs for reproducibility (V-PERF-04).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::exit_code::ToolResult;

const DEFAULT_TOLERANCE: f64 = 1.0;
const EPSILON: f64 = 1e-9;

const HEADER_METRICS: &[(&str, &str)] = &[
    ("iterations", "iterations"),
    ("duration (ms)", "duration_ms"),
    ("throughput (ops/sec)", "throughput_ops_per_sec"),
    ("p50 (us)", "p50_us"),
    ("p95 (us)", "p95_us"),
    ("p99 (us)", "p99_us"),
    ("cpu (%)", "cpu_percent"),
    ("peak rss (mib)", "peak_rss_mib"),
    ("warmup (ms)", "warmup_ms"),
    ("concurrency", "concurrency"),
    ("runs", "runs"),
    ("min (ms)", "min_ms"),
    ("median (ms)", "median_ms"),
    ("max (ms)", "max_ms"),
];

const EXACT_METRICS: &[&str] = &["iterations", "concurrency", "warmup_ms", "runs"];

#[derive(Debug)]
struct InputError(String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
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

fn parse_number(raw: &str, where_: &str) -> Result<f64, InputError> {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("n/a") {
        return Err(InputError(format!("{where_}: not a number ({raw:?})")));
    }
    let value: f64 = text
        .parse()
        .map_err(|_| InputError(format!("{where_}: {text:?} is not a number")))?;
    if !value.is_finite() || value < 0.0 {
        return Err(InputError(format!(
            "{where_}: {raw:?} is not a finite non-negative number"
        )));
    }
    Ok(value)
}

fn parse_results(text: &str) -> Result<BTreeMap<String, BTreeMap<String, f64>>, InputError> {
    let mut results = BTreeMap::new();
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
                "line {lineno}: {} cells, header has {}",
                cells.len(),
                header.len()
            )));
        }
        let mut name = String::new();
        let mut row = BTreeMap::new();
        for (column, cell) in header.iter().zip(cells.iter()) {
            if column == "operation" {
                name = cell.clone();
            } else if let Some(metric) = header_metric(column) {
                row.insert(
                    metric.to_string(),
                    parse_number(cell, &format!("line {lineno} {column}"))?,
                );
            }
        }
        if name.is_empty() {
            return Err(InputError(format!(
                "line {lineno}: row without an operation name"
            )));
        }
        if results.contains_key(&name) {
            return Err(InputError(format!("operation {name:?} appears twice")));
        }
        if row.is_empty() {
            return Err(InputError(format!(
                "operation {name:?} has no comparable metric"
            )));
        }
        results.insert(name, row);
    }
    if results.is_empty() {
        return Err(InputError("no benchmark tables found".into()));
    }
    Ok(results)
}

fn load_budget_tolerances(path: &Path) -> Result<BTreeMap<(String, String), f64>, InputError> {
    let text = fs::read_to_string(path)
        .map_err(|_| InputError(format!("budgets file not found: {}", path.display())))?;
    let document: Value = serde_json::from_str(&text)
        .map_err(|e| InputError(format!("budgets file is not valid JSON: {e}")))?;
    let mut tolerances = BTreeMap::new();
    let budgets = document
        .get("budgets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, entry) in budgets.iter().enumerate() {
        let object = entry
            .as_object()
            .ok_or_else(|| InputError(format!("budgets[{index}] is malformed: not an object")))?;
        let operation = object
            .get("operation")
            .and_then(Value::as_str)
            .ok_or_else(|| InputError(format!("budgets[{index}] is malformed: operation")))?
            .to_string();
        let metric = object
            .get("metric")
            .and_then(Value::as_str)
            .ok_or_else(|| InputError(format!("budgets[{index}] is malformed: metric")))?
            .to_string();
        let tolerance = object
            .get("tolerance")
            .and_then(Value::as_f64)
            .or_else(|| {
                object
                    .get("tolerance")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
            })
            .ok_or_else(|| InputError(format!("budgets[{index}] is malformed: tolerance")))?;
        tolerances.insert((operation, metric), tolerance);
    }
    Ok(tolerances)
}

fn is_exact_metric(metric: &str, operation: &str) -> bool {
    EXACT_METRICS.contains(&metric)
        && !(metric == "iterations" && operation.to_lowercase().contains("sustained"))
}

fn compare(
    first: &BTreeMap<String, BTreeMap<String, f64>>,
    second: &BTreeMap<String, BTreeMap<String, f64>>,
    tolerances: &BTreeMap<(String, String), f64>,
    default_tolerance: f64,
) -> Result<Value, InputError> {
    let mut checks = Vec::new();
    let operations: BTreeSet<_> = first.keys().chain(second.keys()).cloned().collect();
    for operation in operations {
        if !first.contains_key(&operation) || !second.contains_key(&operation) {
            return Err(InputError(format!(
                "operation {operation:?} is missing from one run"
            )));
        }
        let metrics: BTreeSet<_> = first[&operation]
            .keys()
            .chain(second[&operation].keys())
            .cloned()
            .collect();
        for metric in metrics {
            if !first[&operation].contains_key(&metric) || !second[&operation].contains_key(&metric)
            {
                return Err(InputError(format!(
                    "{operation} / {metric}: metric missing from one run"
                )));
            }
            let a = first[&operation][&metric];
            let b = second[&operation][&metric];
            if is_exact_metric(&metric, &operation) {
                if (a - b).abs() > f64::EPSILON {
                    return Err(InputError(format!(
                        "{operation} / {metric}: workload differs ({a} vs {b})"
                    )));
                }
                continue;
            }
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            let ratio = if low > EPSILON {
                high / low
            } else if high <= EPSILON {
                1.0
            } else {
                f64::INFINITY
            };
            let tolerance = tolerances
                .get(&(operation.clone(), metric.clone()))
                .copied()
                .unwrap_or(default_tolerance);
            let limit = 1.0 + tolerance;
            let status = if ratio <= limit + EPSILON {
                "PASS"
            } else {
                "OUT_OF_TOLERANCE"
            };
            checks.push(serde_json::json!({
                "operation": operation,
                "metric": metric,
                "first": a,
                "second": b,
                "ratio": ratio,
                "tolerance": tolerance,
                "limit": limit,
                "status": status,
            }));
        }
    }
    if checks.is_empty() {
        return Err(InputError("the runs share no comparable metric".into()));
    }
    let failures: Vec<Value> = checks
        .iter()
        .filter(|c| c.get("status").and_then(Value::as_str) != Some("PASS"))
        .cloned()
        .collect();
    Ok(serde_json::json!({
        "exit_code": if failures.is_empty() { 0 } else { 1 },
        "checks": checks,
        "failures": failures,
    }))
}

fn median(values: &[f64]) -> f64 {
    let mut ordered = values.to_vec();
    ordered.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = ordered.len();
    if count % 2 == 1 {
        ordered[count / 2]
    } else {
        (ordered[count / 2 - 1] + ordered[count / 2]) / 2.0
    }
}

fn summarize_runs(
    runs: &[BTreeMap<String, BTreeMap<String, f64>>],
    tolerances: &BTreeMap<(String, String), f64>,
    default_tolerance: f64,
) -> Result<Value, InputError> {
    if runs.len() < 2 {
        return Err(InputError(
            "at least two runs are required for a summary".into(),
        ));
    }
    let operations: Vec<String> = runs[0].keys().cloned().collect();
    for (index, run) in runs.iter().enumerate().skip(1) {
        let other: Vec<_> = run.keys().cloned().collect();
        if other != operations {
            let left: BTreeSet<_> = operations.iter().cloned().collect();
            let right: BTreeSet<_> = other.iter().cloned().collect();
            let diff: Vec<_> = left.symmetric_difference(&right).cloned().collect();
            return Err(InputError(format!(
                "run {} does not share operations: {diff:?}",
                index + 1
            )));
        }
    }
    let mut checks = Vec::new();
    for operation in &operations {
        let metrics: Vec<String> = runs[0][operation].keys().cloned().collect();
        for metric in metrics {
            let mut values = Vec::new();
            for (index, run) in runs.iter().enumerate() {
                let Some(value) = run[operation].get(&metric).copied() else {
                    return Err(InputError(format!(
                        "run {}: {operation} / {metric} is missing",
                        index + 1
                    )));
                };
                values.push(value);
            }
            if is_exact_metric(&metric, operation) {
                let unique: BTreeSet<_> = values.iter().map(|v| v.to_bits()).collect();
                if unique.len() != 1 {
                    return Err(InputError(format!(
                        "{operation} / {metric}: workload differs across runs ({values:?})"
                    )));
                }
                continue;
            }
            let low = values.iter().cloned().fold(f64::INFINITY, f64::min);
            let high = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let ratio = if low > EPSILON {
                high / low
            } else if high <= EPSILON {
                1.0
            } else {
                f64::INFINITY
            };
            let tolerance = tolerances
                .get(&(operation.clone(), metric.clone()))
                .copied()
                .unwrap_or(default_tolerance);
            let limit = 1.0 + tolerance;
            let status = if ratio <= limit + EPSILON {
                "PASS"
            } else {
                "UNSTABLE"
            };
            checks.push(serde_json::json!({
                "operation": operation,
                "metric": metric,
                "runs": values.len(),
                "median": median(&values),
                "min": low,
                "max": high,
                "ratio": ratio,
                "tolerance": tolerance,
                "limit": limit,
                "status": status,
            }));
        }
    }
    if checks.is_empty() {
        return Err(InputError("the runs share no comparable metric".into()));
    }
    let unstable: Vec<Value> = checks
        .iter()
        .filter(|c| c.get("status").and_then(Value::as_str) != Some("PASS"))
        .cloned()
        .collect();
    Ok(serde_json::json!({
        "exit_code": if unstable.is_empty() { 0 } else { 1 },
        "checks": checks,
        "unstable": unstable,
    }))
}

fn format_summary(report: &Value, as_json: bool) -> String {
    if as_json {
        return serde_json::to_string_pretty(report).unwrap_or_else(|_| "{}".into());
    }
    let mut lines = Vec::new();
    for check in report["checks"].as_array().into_iter().flatten() {
        lines.push(format!(
            "{:<16} {} / {}: median {:.4} (min {:.4}, max {:.4}, n={}, ratio {:.3}, tolerance {:.1}%, limit {:.3})",
            check["status"].as_str().unwrap_or(""),
            check["operation"].as_str().unwrap_or(""),
            check["metric"].as_str().unwrap_or(""),
            check["median"].as_f64().unwrap_or(0.0),
            check["min"].as_f64().unwrap_or(0.0),
            check["max"].as_f64().unwrap_or(0.0),
            check["runs"].as_u64().unwrap_or(0),
            check["ratio"].as_f64().unwrap_or(0.0),
            check["tolerance"].as_f64().unwrap_or(0.0) * 100.0,
            check["limit"].as_f64().unwrap_or(0.0),
        ));
    }
    lines.push(String::new());
    let unstable = report["unstable"].as_array().map(|a| a.len()).unwrap_or(0);
    if unstable > 0 {
        lines.push(format!(
            "UNSTABLE: {unstable} metric(s) exceed the documented tolerance"
        ));
    } else {
        let n = report["checks"].as_array().map(|a| a.len()).unwrap_or(0);
        lines.push(format!("OK: {n} metric(s) within the documented tolerance"));
    }
    lines.join("\n")
}

fn format_report(report: &Value, as_json: bool) -> String {
    if as_json {
        return serde_json::to_string_pretty(report).unwrap_or_else(|_| "{}".into());
    }
    let mut lines = Vec::new();
    for check in report["checks"].as_array().into_iter().flatten() {
        lines.push(format!(
            "{:<16} {} / {}: {:.4} vs {:.4} (ratio {:.3}, tolerance {:.1}%, limit {:.3})",
            check["status"].as_str().unwrap_or(""),
            check["operation"].as_str().unwrap_or(""),
            check["metric"].as_str().unwrap_or(""),
            check["first"].as_f64().unwrap_or(0.0),
            check["second"].as_f64().unwrap_or(0.0),
            check["ratio"].as_f64().unwrap_or(0.0),
            check["tolerance"].as_f64().unwrap_or(0.0) * 100.0,
            check["limit"].as_f64().unwrap_or(0.0),
        ));
    }
    lines.push(String::new());
    let failures = report["failures"].as_array().map(|a| a.len()).unwrap_or(0);
    if failures > 0 {
        lines.push(format!(
            "FAIL: {failures} metric(s) differ beyond the documented tolerance"
        ));
    } else {
        let n = report["checks"].as_array().map(|a| a.len()).unwrap_or(0);
        lines.push(format!("OK: {n} metric(s) within the documented tolerance"));
    }
    lines.join("\n")
}

fn render(rows: &BTreeMap<String, BTreeMap<String, f64>>) -> String {
    let mut body = String::from(
        "# synthetic\n\n## Smoke benchmark\n\n\
         | Operation | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |\n\
         |---|---|---|---|---|---|\n",
    );
    for (name, row) in rows {
        body.push_str(&format!(
            "| {name} | {} | {:.1} | {:.1} | {:.1} | {:.1} |\n",
            row.get("iterations").copied().unwrap_or(0.0) as i64,
            row.get("throughput_ops_per_sec").copied().unwrap_or(0.0),
            row.get("p50_us").copied().unwrap_or(0.0),
            row.get("p95_us").copied().unwrap_or(0.0),
            row.get("p99_us").copied().unwrap_or(0.0),
        ));
    }
    body
}

fn self_test() -> ToolResult {
    let mut base = BTreeMap::new();
    let mut op = BTreeMap::new();
    op.insert("iterations".into(), 100.0);
    op.insert("throughput_ops_per_sec".into(), 1000.0);
    op.insert("p50_us".into(), 10.0);
    op.insert("p95_us".into(), 20.0);
    op.insert("p99_us".into(), 30.0);
    base.insert("op".into(), op);
    let mut tolerances = BTreeMap::new();
    tolerances.insert(("op".into(), "p95_us".into()), 0.5);

    let expect = |first: &BTreeMap<String, BTreeMap<String, f64>>,
                  second: &BTreeMap<String, BTreeMap<String, f64>>,
                  expected_exit: u8,
                  needle: &str,
                  label: &str,
                  tol: f64|
     -> Result<(), String> {
        let first_text = render(first);
        let second_text = render(second);
        let (actual, detail) = match (parse_results(&first_text), parse_results(&second_text)) {
            (Ok(a), Ok(b)) => match compare(&a, &b, &tolerances, tol) {
                Ok(report) => (
                    report["exit_code"].as_u64().unwrap_or(99) as u8,
                    String::new(),
                ),
                Err(error) => (2, error.0),
            },
            (Err(error), _) | (_, Err(error)) => (2, error.0),
        };
        if actual != expected_exit || (!needle.is_empty() && !detail.contains(needle)) {
            return Err(format!(
                "self-test {label}: expected exit {expected_exit} mentioning {needle:?}, got {actual} {detail:?}"
            ));
        }
        Ok(())
    };

    if let Err(error) = expect(&base, &base, 0, "", "identical runs", DEFAULT_TOLERANCE) {
        return ToolResult::Fail(error);
    }
    let mut within = base.clone();
    within.get_mut("op").unwrap().insert("p50_us".into(), 15.0);
    if let Err(error) = expect(
        &base,
        &within,
        0,
        "",
        "within default tolerance",
        DEFAULT_TOLERANCE,
    ) {
        return ToolResult::Fail(error);
    }
    let mut over = base.clone();
    over.get_mut("op").unwrap().insert("p50_us".into(), 40.0);
    if let Err(error) = expect(
        &base,
        &over,
        1,
        "",
        "beyond default tolerance",
        DEFAULT_TOLERANCE,
    ) {
        return ToolResult::Fail(error);
    }
    let mut over_budget = base.clone();
    over_budget
        .get_mut("op")
        .unwrap()
        .insert("p95_us".into(), 40.0);
    if let Err(error) = expect(
        &base,
        &over_budget,
        1,
        "",
        "beyond budget tolerance",
        DEFAULT_TOLERANCE,
    ) {
        return ToolResult::Fail(error);
    }

    let mut missing_lines: Vec<String> = render(&base).lines().map(str::to_string).collect();
    let row = missing_lines
        .iter()
        .position(|line| line.starts_with("| op |"))
        .unwrap_or(0);
    let mut cells: Vec<String> = missing_lines[row]
        .trim_matches('|')
        .split('|')
        .map(|c| c.to_string())
        .collect();
    cells.pop();
    missing_lines[row] = format!("|{}|", cells.join("|"));
    let missing_text = format!("{}\n", missing_lines.join("\n"));
    let first_text = render(&base);
    let (actual, detail) = match (parse_results(&first_text), parse_results(&missing_text)) {
        (Ok(a), Ok(b)) => match compare(&a, &b, &tolerances, DEFAULT_TOLERANCE) {
            Ok(report) => (
                report["exit_code"].as_u64().unwrap_or(99) as u8,
                String::new(),
            ),
            Err(error) => (2, error.0),
        },
        (Err(error), _) | (_, Err(error)) => (2, error.0),
    };
    if actual != 2 || !detail.contains("header has") {
        return ToolResult::Fail(format!(
            "self-test metric missing from one run: expected exit 2 mentioning \"header has\", got {actual} {detail:?}"
        ));
    }

    let mut changed_work = base.clone();
    changed_work
        .get_mut("op")
        .unwrap()
        .insert("iterations".into(), 200.0);
    if let Err(error) = expect(
        &base,
        &changed_work,
        2,
        "workload differs",
        "workload mismatch",
        DEFAULT_TOLERANCE,
    ) {
        return ToolResult::Fail(error);
    }
    let mut other = base.clone();
    other.insert("other".into(), base["op"].clone());
    if let Err(error) = expect(
        &base,
        &other,
        2,
        "missing",
        "operation missing",
        DEFAULT_TOLERANCE,
    ) {
        return ToolResult::Fail(error);
    }

    let expect_summary = |run_set: Vec<BTreeMap<String, BTreeMap<String, f64>>>,
                          expected_exit: u8,
                          needle: &str,
                          label: &str|
     -> Result<(), String> {
        let (actual, detail) = match summarize_runs(&run_set, &tolerances, DEFAULT_TOLERANCE) {
            Ok(report) => (
                report["exit_code"].as_u64().unwrap_or(99) as u8,
                String::new(),
            ),
            Err(error) => (2, error.0),
        };
        if actual != expected_exit || (!needle.is_empty() && !detail.contains(needle)) {
            return Err(format!(
                "self-test {label}: expected exit {expected_exit} mentioning {needle:?}, got {actual} {detail:?}"
            ));
        }
        Ok(())
    };

    let parsed_base = parse_results(&render(&base)).expect("parse base");
    let parsed_within = parse_results(&render(&within)).expect("parse within");
    let parsed_over = parse_results(&render(&over)).expect("parse over");
    let parsed_changed = parse_results(&render(&changed_work)).expect("parse changed");
    for result in [
        expect_summary(
            vec![
                parsed_base.clone(),
                parsed_base.clone(),
                parsed_base.clone(),
            ],
            0,
            "",
            "summary identical",
        ),
        expect_summary(
            vec![parsed_base.clone(), parsed_within, parsed_base.clone()],
            0,
            "",
            "summary within",
        ),
        expect_summary(
            vec![parsed_base.clone(), parsed_over, parsed_base.clone()],
            1,
            "",
            "summary beyond",
        ),
        expect_summary(
            vec![parsed_base.clone(), parsed_changed, parsed_base.clone()],
            2,
            "workload differs",
            "summary workload",
        ),
        expect_summary(vec![parsed_base], 2, "at least two", "summary single run"),
    ] {
        if let Err(error) = result {
            return ToolResult::Fail(error);
        }
    }

    ToolResult::Ok(
        "self-test: OK (identical, within, beyond, budget, missing, workload, \
         summary identical/within/beyond/workload/single)"
            .into(),
    )
}

pub fn run(
    integration_root: &Path,
    first: Option<&Path>,
    second: Option<&Path>,
    runs: &[PathBuf],
    budgets: Option<&Path>,
    default_tolerance: f64,
    json: bool,
    self_test_flag: bool,
) -> ToolResult {
    if self_test_flag {
        return self_test();
    }
    if !runs.is_empty() && (first.is_some() || second.is_some()) {
        return ToolResult::Usage("use either --runs or --first/--second, not both".into());
    }
    if runs.is_empty() && !(first.is_some() && second.is_some()) {
        return ToolResult::Usage(
            "--first and --second are required (or use --runs / --self-test)".into(),
        );
    }
    let budgets_path = budgets
        .map(Path::to_path_buf)
        .unwrap_or_else(|| integration_root.join("benchmarks/budgets.json"));
    let tolerances = match load_budget_tolerances(&budgets_path) {
        Ok(t) => t,
        Err(error) => return ToolResult::Usage(error.0),
    };
    if !runs.is_empty() {
        let mut parsed = Vec::new();
        for path in runs {
            let text = match fs::read_to_string(path) {
                Ok(t) => t,
                Err(_) => {
                    return ToolResult::Usage(format!("{}: no such file", path.display()));
                }
            };
            match parse_results(&text) {
                Ok(r) => parsed.push(r),
                Err(error) => return ToolResult::Usage(error.0),
            }
        }
        return match summarize_runs(&parsed, &tolerances, default_tolerance) {
            Ok(summary) => {
                let formatted = format_summary(&summary, json);
                let code = summary["exit_code"].as_u64().unwrap_or(1) as u8;
                if code == 0 {
                    ToolResult::Ok(formatted)
                } else {
                    println!("{formatted}");
                    ToolResult::Fail(String::new())
                }
            }
            Err(error) => ToolResult::Usage(error.0),
        };
    }
    let first = first.expect("validated");
    let second = second.expect("validated");
    let first_text = match fs::read_to_string(first) {
        Ok(t) => t,
        Err(_) => return ToolResult::Usage(format!("{}: no such file", first.display())),
    };
    let second_text = match fs::read_to_string(second) {
        Ok(t) => t,
        Err(_) => {
            return ToolResult::Usage(format!("{}: no such file", second.display()));
        }
    };
    let first_parsed = match parse_results(&first_text) {
        Ok(r) => r,
        Err(error) => return ToolResult::Usage(error.0),
    };
    let second_parsed = match parse_results(&second_text) {
        Ok(r) => r,
        Err(error) => return ToolResult::Usage(error.0),
    };
    match compare(
        &first_parsed,
        &second_parsed,
        &tolerances,
        default_tolerance,
    ) {
        Ok(report) => {
            let formatted = format_report(&report, json);
            let code = report["exit_code"].as_u64().unwrap_or(1) as u8;
            if code == 0 {
                ToolResult::Ok(formatted)
            } else {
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
        match self_test() {
            ToolResult::Ok(_) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}
