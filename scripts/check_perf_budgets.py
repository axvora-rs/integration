#!/usr/bin/env python3
"""Check AXVORA benchmark results against the performance regression budgets.

Budgets live in ``benchmarks/budgets.json`` (V-PERF-05). The checker is
stdlib-only and accepts the markdown table written by the benchmark harness
(``docs/benchmarks/results.md``) or the equivalent JSON.

Exit codes:
    0  every budgeted metric is within its budget
    1  at least one metric regressed beyond its tolerance
    2  missing, malformed or ambiguous input (results, budgets or CLI usage)

Usage:
    python3 scripts/check_perf_budgets.py --results docs/benchmarks/results.md
    python3 scripts/check_perf_budgets.py --baseline old.md --results new.md
    python3 scripts/check_perf_budgets.py --self-test
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

DEFAULT_BUDGETS = Path(__file__).resolve().parent.parent / "benchmarks" / "budgets.json"

# Harness column headers -> metric keys. Compared after normalisation.
HEADER_METRICS = {
    "iterations": "iterations",
    "duration (ms)": "duration_ms",
    "throughput (ops/sec)": "throughput_ops_per_sec",
    "p50 (us)": "p50_us",
    "p95 (us)": "p95_us",
    "p99 (us)": "p99_us",
}

NAME_KEYS = ("operation", "name")
EPSILON = 1e-9


class InputError(Exception):
    """Missing, malformed or ambiguous input."""


def normalize_header(cell: str) -> str:
    return " ".join(cell.replace("\u00b5", "u").replace("\u03bc", "u").lower().split())


def parse_number(raw: object, where: str) -> float:
    if isinstance(raw, bool):
        raise InputError(f"{where}: boolean is not a number")
    if isinstance(raw, (int, float)):
        value = float(raw)
    elif isinstance(raw, str):
        text = raw.strip()
        if not text:
            raise InputError(f"{where}: empty value")
        try:
            value = float(text)
        except ValueError as error:
            raise InputError(f"{where}: {text!r} is not a number") from error
    else:
        raise InputError(f"{where}: unsupported value {raw!r}")
    if not math.isfinite(value):
        raise InputError(f"{where}: {raw!r} is not finite")
    if value < 0:
        raise InputError(f"{where}: {raw!r} is negative")
    return value


def parse_markdown(text: str) -> list[dict[str, float]]:
    rows: list[dict[str, float]] = []
    header: list[str] | None = None
    for lineno, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if not stripped.startswith("|"):
            header = None
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if not cells:
            continue
        if all(set(cell) <= set("-: ") and cell for cell in cells):
            continue  # separator row
        normalized = [normalize_header(cell) for cell in cells]
        if "operation" in normalized:
            header = normalized
            continue
        if header is None:
            continue
        if len(cells) != len(header):
            raise InputError(
                f"line {lineno}: {len(cells)} cells but header has {len(header)}"
            )
        row: dict[str, float] = {}
        name = ""
        for column, cell in zip(header, cells):
            if column == "operation":
                name = cell
            elif column in HEADER_METRICS:
                row[HEADER_METRICS[column]] = parse_number(
                    cell, f"line {lineno} {column}"
                )
        if not name:
            raise InputError(f"line {lineno}: row without an operation name")
        row["name"] = name  # type: ignore[assignment]
        rows.append(row)
    return rows


def record_to_row(record: object, where: str) -> dict[str, float]:
    if not isinstance(record, dict):
        raise InputError(f"{where}: expected an object, got {type(record).__name__}")
    name = None
    for key in NAME_KEYS:
        if isinstance(record.get(key), str) and record[key].strip():
            name = record[key].strip()
            break
    if name is None:
        raise InputError(f"{where}: record has no 'operation'/'name'")
    row: dict[str, float] = {"name": name}
    metrics = record.get("metrics")
    if metrics is not None and not isinstance(metrics, dict):
        raise InputError(f"{where}: 'metrics' must be an object")
    for key, value in record.items():
        if key in NAME_KEYS or key == "metrics":
            continue
        if key in HEADER_METRICS.values():
            row[key] = parse_number(value, f"{where} {name} {key}")
    if isinstance(metrics, dict):
        for key, value in metrics.items():
            if key not in HEADER_METRICS.values():
                continue
            if key in row:
                raise InputError(f"{where} {name}: metric {key} given twice")
            row[key] = parse_number(value, f"{where} {name} {key}")
    return row


def parse_results(text: str) -> dict[str, dict[str, float]]:
    """Parse a results artifact into {operation: {metric: value}}."""
    if not text.strip():
        raise InputError("results are empty")
    rows: list[dict[str, float]]
    stripped = text.lstrip()
    if stripped.startswith("[") or stripped.startswith("{"):
        try:
            document = json.loads(text)
        except json.JSONDecodeError as error:
            raise InputError(f"invalid JSON: {error}") from error
        if isinstance(document, dict) and isinstance(document.get("results"), list):
            document = document["results"]
        if not isinstance(document, list):
            raise InputError("JSON results must be a list or {'results': [...]}")
        rows = [
            record_to_row(record, f"record {index}")
            for index, record in enumerate(document)
        ]
    else:
        rows = parse_markdown(text)
    if not rows:
        raise InputError("no benchmark rows found")

    results: dict[str, dict[str, float]] = {}
    for row in rows:
        name = row.pop("name")
        existing = results.get(name)
        if existing is None:
            results[str(name)] = row
        elif existing == row:
            continue  # identical duplicate (e.g. the same table pasted twice)
        else:
            raise InputError(
                f"ambiguous duplicate operation {name!r} with different values"
            )
    return results


def load_budgets(path: Path) -> list[dict[str, object]]:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as error:
        raise InputError(f"budgets file not found: {path}") from error
    except json.JSONDecodeError as error:
        raise InputError(f"budgets file is not valid JSON: {error}") from error
    if not isinstance(document, dict) or not isinstance(document.get("budgets"), list):
        raise InputError("budgets file must be an object with a 'budgets' list")
    if not document["budgets"]:
        raise InputError("budgets list is empty")
    budgets: list[dict[str, object]] = []
    for index, entry in enumerate(document["budgets"]):
        where = f"budgets[{index}]"
        if not isinstance(entry, dict):
            raise InputError(f"{where}: expected an object")
        for key in ("operation", "metric", "direction", "baseline", "tolerance"):
            if key not in entry:
                raise InputError(f"{where}: missing {key!r}")
        if entry["direction"] not in ("higher_is_worse", "lower_is_worse"):
            raise InputError(f"{where}: invalid direction {entry['direction']!r}")
        entry = dict(entry)
        entry["baseline"] = parse_number(entry["baseline"], f"{where} baseline")
        entry["tolerance"] = parse_number(entry["tolerance"], f"{where} tolerance")
        if entry["baseline"] <= 0:
            raise InputError(f"{where}: baseline must be positive")
        budgets.append(entry)
    return budgets


def threshold(entry: dict[str, object], baseline: float) -> float:
    tolerance = float(entry["tolerance"])
    if entry["direction"] == "higher_is_worse":
        return baseline * (1.0 + tolerance)
    return baseline / (1.0 + tolerance)


def exceeds(entry: dict[str, object], value: float, limit: float) -> bool:
    if entry["direction"] == "higher_is_worse":
        return value > limit + EPSILON
    return value < limit - EPSILON


def evaluate(
    results_text: str,
    budgets: list[dict[str, object]],
    baseline_text: str | None = None,
) -> dict[str, object]:
    """Evaluate results against budgets; raises InputError on bad input."""
    results = parse_results(results_text)
    baseline_results = (
        parse_results(baseline_text) if baseline_text is not None else None
    )

    checks: list[dict[str, object]] = []
    for entry in budgets:
        operation = str(entry["operation"])
        metric = str(entry["metric"])
        where = f"{operation} / {metric}"
        row = results.get(operation)
        if row is None:
            raise InputError(f"missing operation {operation!r} in results")
        if metric not in row:
            raise InputError(f"missing metric {metric!r} for {operation!r}")
        value = row[metric]
        if baseline_results is not None:
            baseline_row = baseline_results.get(operation)
            if baseline_row is None:
                raise InputError(f"missing operation {operation!r} in baseline results")
            if metric not in baseline_row:
                raise InputError(
                    f"missing baseline metric {metric!r} for {operation!r}"
                )
            baseline = baseline_row[metric]
            if baseline <= 0:
                raise InputError(f"baseline {where} must be positive")
        else:
            baseline = float(entry["baseline"])
        limit = threshold(entry, baseline)
        regressed = exceeds(entry, value, limit)
        checks.append(
            {
                "operation": operation,
                "metric": metric,
                "value": value,
                "baseline": baseline,
                "tolerance": float(entry["tolerance"]),
                "limit": limit,
                "direction": entry["direction"],
                "unit": entry.get("unit", ""),
                "status": "REGRESSION" if regressed else "PASS",
            }
        )
    regressions = [check for check in checks if check["status"] == "REGRESSION"]
    return {
        "exit_code": 1 if regressions else 0,
        "checks": checks,
        "regressions": regressions,
        "operations": sorted(results),
    }


def format_report(report: dict[str, object], as_json: bool) -> str:
    if as_json:
        return json.dumps(report, indent=2, sort_keys=True)
    lines = []
    checks = report["checks"]
    for check in checks:  # type: ignore[union-attr]
        unit = f" {check['unit']}" if check["unit"] else ""
        lines.append(
            "{status:<10} {operation} / {metric}: {value:.4f}{unit} "
            "(baseline {baseline:.4f}{unit}, tolerance {tolerance:.1%}, limit {limit:.4f}{unit})".format(
                unit=unit, **{key: value for key, value in check.items() if key != "unit"}
            )
        )
    regressions = report["regressions"]
    if regressions:  # type: ignore[truthy-bool]
        lines.append("")
        lines.append(f"FAIL: {len(regressions)} regression(s) beyond the recorded tolerance")
    else:
        lines.append("")
        lines.append(f"OK: {len(checks)} budgeted metric(s) within budget")  # type: ignore[arg-type]
    return "\n".join(lines)


def run_check(args: argparse.Namespace) -> int:
    try:
        budgets = load_budgets(Path(args.budgets))
        results_text = Path(args.results).read_text(encoding="utf-8")
        baseline_text = None
        if args.baseline:
            baseline_text = Path(args.baseline).read_text(encoding="utf-8")
        report = evaluate(results_text, budgets, baseline_text)
    except FileNotFoundError as error:
        print(f"error: {error.filename}: no such file", file=sys.stderr)
        return 2
    except InputError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(format_report(report, args.json))
    return int(report["exit_code"])


def render_markdown(results: dict[str, dict[str, float]]) -> str:
    header = (
        "| Operation | Iterations | Duration (ms) | Throughput (ops/sec) "
        "| p50 (µs) | p95 (µs) | p99 (µs) |\n"
        "|---|---|---|---|---|---|---|\n"
    )
    body = "".join(
        "| {name} | {iterations} | {duration_ms:.2f} | {throughput_ops_per_sec:.1f} "
        "| {p50_us:.1f} | {p95_us:.1f} | {p99_us:.1f} |\n".format(name=name, **row)
        for name, row in results.items()
    )
    return "# AXVORA Benchmark Results\n\n" + header + body


def budget_values(
    budgets: list[dict[str, object]], scale: float = 1.0
) -> dict[str, dict[str, float]]:
    """Synthetic result rows for the self-test.

    Every value is derived from the recorded budgets (never presented as a
    measurement): ``scale`` moves each metric towards or past its limit.
    """
    results: dict[str, dict[str, float]] = {}
    for entry in budgets:
        operation = str(entry["operation"])
        metric = str(entry["metric"])
        baseline = float(entry["baseline"])
        direction = entry["direction"]
        if scale == 1.0:
            value = baseline
        else:
            limit = threshold(entry, baseline)
            sign = 1.0 if direction == "higher_is_worse" else -1.0
            value = baseline + sign * (limit - baseline) * scale
        row = results.setdefault(
            operation,
            {
                "iterations": 100,
                "duration_ms": 1.0,
                "throughput_ops_per_sec": 1.0,
                "p50_us": 1.0,
                "p95_us": 1.0,
                "p99_us": 1.0,
            },
        )
        row[metric] = value
        # Keep the throughput/derived fields self-consistent enough to parse.
        if (
            metric in ("p50_us", "p95_us", "p99_us")
            and row["throughput_ops_per_sec"] == 1.0
        ):
            row["throughput_ops_per_sec"] = 1_000_000.0 / max(value, 1e-9)
    return results


def run_self_test(args: argparse.Namespace) -> int:
    budgets = load_budgets(Path(args.budgets))
    cases: list[tuple[str, str, str | None, int]] = []

    baseline_md = render_markdown(budget_values(budgets))
    noise_md = render_markdown(budget_values(budgets, scale=0.5))
    regression_md = render_markdown(budget_values(budgets, scale=1.1))

    first = budgets[0]
    regressed_op = str(first["operation"])
    regressed_metric = str(first["metric"])
    missing_md = baseline_md.replace(f"| {regressed_op} |", "| removed-operation |")
    rows = [line for line in baseline_md.splitlines() if line.startswith("| ")]
    # Corrupt the first numeric cell of the metric we care about deterministically.
    header_cells = [cell.strip() for cell in rows[0].strip("|").split("|")]
    metric_column = header_cells.index(
        {
            "p50_us": "p50 (µs)",
            "p95_us": "p95 (µs)",
            "p99_us": "p99 (µs)",
            "throughput_ops_per_sec": "Throughput (ops/sec)",
        }[regressed_metric]
    )
    target_row = next(
        index for index, line in enumerate(rows[1:], start=1) if regressed_op in line
    )
    cells = rows[target_row].strip("|").split("|")
    cells[metric_column] = " not-a-number "
    corrupt_rows = list(rows)
    corrupt_rows[target_row] = "|" + "|".join(cells) + "|"
    malformed_md = "\n".join(corrupt_rows) + "\n"
    conflicting = rows[target_row].strip("|").split("|")
    conflicting[metric_column] = " 999999.0 "
    duplicate_md = baseline_md + "|" + "|".join(conflicting) + "|\n"

    cases.append(("accepts recorded baseline", baseline_md, None, 0))
    cases.append(("accepts noise within tolerance", noise_md, None, 0))
    cases.append(("rejects regression beyond tolerance", regression_md, None, 1))
    cases.append(("rejects missing operation", missing_md, None, 2))
    cases.append(("rejects malformed number", malformed_md, None, 2))
    cases.append(("rejects ambiguous duplicate", duplicate_md, None, 2))
    cases.append(("rejects empty input", "", None, 2))
    cases.append(("paired mode accepts identical runs", baseline_md, baseline_md, 0))
    cases.append(("paired mode rejects regression", regression_md, baseline_md, 1))

    failures = 0
    print("Performance budget self-test")
    for name, results_text, paired_text, expected in cases:
        try:
            report = evaluate(results_text, budgets, paired_text)
            actual = int(report["exit_code"])
            detail = ""
        except InputError as error:
            actual = 2
            detail = f" ({error})"
        status = "PASS" if actual == expected else "FAIL"
        if actual != expected:
            failures += 1
        print(f"  {status}: {name}: expected exit {expected}, got {actual}{detail}")
    if failures:
        print(f"\nSelf-test FAILED: {failures} case(s)")
        return 1
    print(f"\nSelf-test passed: {len(cases)} cases")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--budgets", default=str(DEFAULT_BUDGETS), help="budgets JSON")
    parser.add_argument("--results", help="benchmark results (markdown table or JSON)")
    parser.add_argument(
        "--baseline",
        help="optional baseline results; when given, tolerances are applied to that run "
        "instead of the recorded absolute baselines (hardware-relative comparison)",
    )
    parser.add_argument("--json", action="store_true", help="machine-readable report")
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="prove the checker accepts noise, rejects regressions and rejects bad input",
    )
    args = parser.parse_args(argv)
    if args.self_test:
        return run_self_test(args)
    if not args.results:
        parser.error("--results is required (or use --self-test)")
    return run_check(args)


if __name__ == "__main__":
    sys.exit(main())
