#!/usr/bin/env python3
"""Compare two AXVORA benchmark runs for reproducibility (V-PERF-04).

Both runs must come from the same hardware class. For every metric present in
both result files the ratio ``max/min`` must stay within a documented
tolerance:

* smoke-benchmark metrics use the evidence-derived tolerance recorded in
  ``benchmarks/budgets.json`` (the spread that set the regression budget),
* metrics without a budget (sustained load, cold start) use the default
  tolerance, ``--default-tolerance`` (1.0 = a factor of two), because only two
  runs exist and inventing a tighter bound would not be evidence-based.

The comparison is symmetric: it never cherry-picks the better run, and a
metric that appears in only one run is an input error, not a silent skip.

With ``--runs`` (three or more files) every metric is summarised over all runs
instead: median, min, max and the ``max/min`` ratio, classified against the same
tolerances. No run is discarded; a metric is only stable when every run stays
inside the limit.

Exit codes: 0 within tolerance, 1 beyond tolerance, 2 bad input.

Usage:
    python3 scripts/compare_benchmark_runs.py --first run-1.md --second run-2.md
    python3 scripts/compare_benchmark_runs.py --runs r1.md r2.md r3.md
    python3 scripts/compare_benchmark_runs.py --first a.md --second b.md --json
    python3 scripts/compare_benchmark_runs.py --self-test
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
from pathlib import Path

DEFAULT_BUDGETS = Path(__file__).resolve().parent.parent / "benchmarks" / "budgets.json"
DEFAULT_TOLERANCE = 1.0
EPSILON = 1e-9

# Column headers of every harness table, normalised, mapped to metric keys.
HEADER_METRICS = {
    "iterations": "iterations",
    "duration (ms)": "duration_ms",
    "throughput (ops/sec)": "throughput_ops_per_sec",
    "p50 (us)": "p50_us",
    "p95 (us)": "p95_us",
    "p99 (us)": "p99_us",
    "cpu (%)": "cpu_percent",
    "peak rss (mib)": "peak_rss_mib",
    "warmup (ms)": "warmup_ms",
    "concurrency": "concurrency",
    "runs": "runs",
    "min (ms)": "min_ms",
    "median (ms)": "median_ms",
    "max (ms)": "max_ms",
}

# Metrics that describe the fixed workload, not a measurement: they must match
# exactly, otherwise the two runs measured different work.
EXACT_METRICS = {"iterations", "concurrency", "warmup_ms", "runs"}


class InputError(Exception):
    """Missing, malformed or ambiguous input."""


def normalize_header(cell: str) -> str:
    return " ".join(cell.replace("\u00b5", "u").replace("\u03bc", "u").lower().split())


def parse_number(raw: str, where: str) -> float:
    text = raw.strip()
    if not text or text.lower() == "n/a":
        raise InputError(f"{where}: not a number ({raw!r})")
    try:
        value = float(text)
    except ValueError as error:
        raise InputError(f"{where}: {text!r} is not a number") from error
    if not math.isfinite(value) or value < 0:
        raise InputError(f"{where}: {raw!r} is not a finite non-negative number")
    return value


def parse_results(text: str) -> dict[str, dict[str, float]]:
    """Returns ``{operation: {metric: value}}`` for every table in the file."""
    results: dict[str, dict[str, float]] = {}
    header: list[str] | None = None
    for lineno, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if not stripped.startswith("|"):
            header = None
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if all(cell and set(cell) <= set("-: ") for cell in cells):
            continue
        normalized = [normalize_header(cell) for cell in cells]
        if "operation" in normalized:
            header = normalized
            continue
        if header is None:
            continue
        if len(cells) != len(header):
            raise InputError(
                f"line {lineno}: {len(cells)} cells, header has {len(header)}"
            )
        name = ""
        row: dict[str, float] = {}
        for column, cell in zip(header, cells):
            if column == "operation":
                name = cell
            elif column in HEADER_METRICS:
                row[HEADER_METRICS[column]] = parse_number(
                    cell, f"line {lineno} {column}"
                )
        if not name:
            raise InputError(f"line {lineno}: row without an operation name")
        if name in results:
            raise InputError(f"operation {name!r} appears twice")
        if not row:
            raise InputError(f"operation {name!r} has no comparable metric")
        results[name] = row
    if not results:
        raise InputError("no benchmark tables found")
    return results


def load_budget_tolerances(path: Path) -> dict[tuple[str, str], float]:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as error:
        raise InputError(f"budgets file not found: {path}") from error
    except json.JSONDecodeError as error:
        raise InputError(f"budgets file is not valid JSON: {error}") from error
    tolerances: dict[tuple[str, str], float] = {}
    for index, entry in enumerate(document.get("budgets", [])):
        try:
            key = (str(entry["operation"]), str(entry["metric"]))
            tolerance = float(entry["tolerance"])
        except (KeyError, TypeError, ValueError) as error:
            raise InputError(f"budgets[{index}] is malformed: {error}") from error
        tolerances[key] = tolerance
    return tolerances


def compare(
    first: dict[str, dict[str, float]],
    second: dict[str, dict[str, float]],
    tolerances: dict[tuple[str, str], float],
    default_tolerance: float,
) -> dict[str, object]:
    checks = []
    for operation in sorted(set(first) | set(second)):
        if operation not in first or operation not in second:
            raise InputError(f"operation {operation!r} is missing from one run")
        metrics = sorted(set(first[operation]) | set(second[operation]))
        for metric in metrics:
            if metric not in first[operation] or metric not in second[operation]:
                raise InputError(f"{operation} / {metric}: metric missing from one run")
            a = first[operation][metric]
            b = second[operation][metric]
            if metric in EXACT_METRICS and not (
                metric == "iterations" and "sustained" in operation.lower()
            ):
                if a != b:
                    raise InputError(
                        f"{operation} / {metric}: workload differs ({a} vs {b})"
                    )
                continue
            low, high = sorted((a, b))
            ratio = (
                high / low if low > EPSILON else (1.0 if high <= EPSILON else math.inf)
            )
            tolerance = tolerances.get((operation, metric), default_tolerance)
            limit = 1.0 + tolerance
            checks.append(
                {
                    "operation": operation,
                    "metric": metric,
                    "first": a,
                    "second": b,
                    "ratio": ratio,
                    "tolerance": tolerance,
                    "limit": limit,
                    "status": "PASS"
                    if ratio <= limit + EPSILON
                    else "OUT_OF_TOLERANCE",
                }
            )
    if not checks:
        raise InputError("the runs share no comparable metric")
    failures = [check for check in checks if check["status"] != "PASS"]
    return {
        "exit_code": 1 if failures else 0,
        "checks": checks,
        "failures": failures,
    }


def summarize_runs(
    runs: list[dict[str, dict[str, float]]],
    tolerances: dict[tuple[str, str], float],
    default_tolerance: float,
) -> dict[str, object]:
    """Summarises every metric over ``runs`` (median, min, max, spread).

    All runs are kept: min/max come from the complete set, never from a
    cherry-picked subset, and every run must contain the same operations and
    metrics (the workload descriptors must also match exactly).
    """
    if len(runs) < 2:
        raise InputError("at least two runs are required for a summary")
    operations = sorted(runs[0])
    for index, run in enumerate(runs[1:], start=2):
        if sorted(run) != operations:
            diff = sorted(set(operations) ^ set(run))
            raise InputError(f"run {index} does not share operations: {diff}")
    checks = []
    for operation in operations:
        metrics = sorted(runs[0][operation])
        for metric in metrics:
            values = []
            for index, run in enumerate(runs, start=1):
                if metric not in run[operation]:
                    raise InputError(f"run {index}: {operation} / {metric} is missing")
                values.append(run[operation][metric])
            if metric in EXACT_METRICS and not (
                metric == "iterations" and "sustained" in operation.lower()
            ):
                if len(set(values)) != 1:
                    raise InputError(
                        f"{operation} / {metric}: workload differs across runs ({values})"
                    )
                continue
            low, high = min(values), max(values)
            ratio = (
                high / low if low > EPSILON else (1.0 if high <= EPSILON else math.inf)
            )
            tolerance = tolerances.get((operation, metric), default_tolerance)
            limit = 1.0 + tolerance
            checks.append(
                {
                    "operation": operation,
                    "metric": metric,
                    "runs": len(values),
                    "median": statistics.median(values),
                    "min": low,
                    "max": high,
                    "ratio": ratio,
                    "tolerance": tolerance,
                    "limit": limit,
                    "status": "PASS" if ratio <= limit + EPSILON else "UNSTABLE",
                }
            )
    if not checks:
        raise InputError("the runs share no comparable metric")
    unstable = [check for check in checks if check["status"] != "PASS"]
    return {
        "exit_code": 1 if unstable else 0,
        "checks": checks,
        "unstable": unstable,
    }


def format_summary(report: dict[str, object], as_json: bool) -> str:
    if as_json:
        return json.dumps(report, indent=2, sort_keys=True)
    lines = []
    for check in report["checks"]:  # type: ignore[union-attr]
        lines.append(
            "{status:<16} {operation} / {metric}: median {median:.4f} "
            "(min {min:.4f}, max {max:.4f}, n={runs}, ratio {ratio:.3f}, "
            "tolerance {tolerance:.1%}, limit {limit:.3f})".format(**check)
        )
    unstable = report["unstable"]
    lines.append("")
    if unstable:  # type: ignore[truthy-bool]
        lines.append(
            f"UNSTABLE: {len(unstable)} metric(s) exceed the documented tolerance"
        )
    else:
        lines.append(
            f"OK: {len(report['checks'])} metric(s) within the documented tolerance"  # type: ignore[arg-type]
        )
    return "\n".join(lines)


def format_report(report: dict[str, object], as_json: bool) -> str:
    if as_json:
        return json.dumps(report, indent=2, sort_keys=True)
    lines = []
    for check in report["checks"]:  # type: ignore[union-attr]
        lines.append(
            "{status:<16} {operation} / {metric}: {first:.4f} vs {second:.4f} "
            "(ratio {ratio:.3f}, tolerance {tolerance:.1%}, limit {limit:.3f})".format(
                **check
            )
        )
    failures = report["failures"]
    lines.append("")
    if failures:  # type: ignore[truthy-bool]
        lines.append(
            f"FAIL: {len(failures)} metric(s) differ beyond the documented tolerance"
        )
    else:
        lines.append(
            f"OK: {len(report['checks'])} metric(s) within the documented tolerance"  # type: ignore[arg-type]
        )
    return "\n".join(lines)


def render(rows: dict[str, dict[str, float]]) -> str:
    header = (
        "| Operation | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |\n"
        "|---|---|---|---|---|---|\n"
    )
    body = "".join(
        "| {name} | {iterations} | {throughput_ops_per_sec:.1f} | {p50_us:.1f} "
        "| {p95_us:.1f} | {p99_us:.1f} |\n".format(name=name, **row)
        for name, row in rows.items()
    )
    return "# synthetic\n\n## Smoke benchmark\n\n" + header + body


def self_test() -> None:
    base = {
        "op": {
            "iterations": 100,
            "throughput_ops_per_sec": 1000.0,
            "p50_us": 10.0,
            "p95_us": 20.0,
            "p99_us": 30.0,
        }
    }
    tolerances = {("op", "p95_us"): 0.5}

    def expect(first, second, expected_exit, needle, label, tol=DEFAULT_TOLERANCE):
        first_text = render(first) if isinstance(first, dict) else first
        second_text = render(second) if isinstance(second, dict) else second
        try:
            report = compare(
                parse_results(first_text),
                parse_results(second_text),
                tolerances,
                tol,
            )
            actual = int(report["exit_code"])
            detail = ""
        except InputError as error:
            actual = 2
            detail = str(error)
        if actual != expected_exit or (needle and needle not in detail):
            raise SystemExit(
                f"self-test {label}: expected exit {expected_exit} "
                f"mentioning {needle!r}, got {actual} {detail!r}"
            )

    expect(base, base, 0, "", "identical runs")
    within = {k: dict(v) for k, v in base.items()}
    within["op"]["p50_us"] = 15.0  # 1.5x within the 2x default
    expect(base, within, 0, "", "within default tolerance")
    over = {k: dict(v) for k, v in base.items()}
    over["op"]["p50_us"] = 40.0  # 4x beyond the 2x default
    expect(base, over, 1, "", "beyond default tolerance")
    over_budget = {k: dict(v) for k, v in base.items()}
    over_budget["op"]["p95_us"] = 40.0  # 2x but the budget allows only 1.5x
    expect(base, over_budget, 1, "", "beyond budget tolerance")
    missing = render(base).splitlines()
    row = next(index for index, line in enumerate(missing) if line.startswith("| op |"))
    cells = missing[row].strip("|").split("|")
    del cells[-1]  # drop the p99 column
    missing[row] = "|" + "|".join(cells) + "|"
    expect(
        render(base),
        "\n".join(missing) + "\n",
        2,
        "header has",
        "metric missing from one run",
    )
    changed_work = {k: dict(v) for k, v in base.items()}
    changed_work["op"]["iterations"] = 200
    expect(base, changed_work, 2, "workload differs", "workload mismatch")
    expect(base, {**base, "other": dict(base["op"])}, 2, "missing", "operation missing")

    def expect_summary(run_set, expected_exit, needle, label):
        try:
            report = summarize_runs(run_set, tolerances, DEFAULT_TOLERANCE)
            actual = int(report["exit_code"])
            detail = ""
        except InputError as error:
            actual = 2
            detail = str(error)
        if actual != expected_exit or (needle and needle not in detail):
            raise SystemExit(
                f"self-test {label}: expected exit {expected_exit} "
                f"mentioning {needle!r}, got {actual} {detail!r}"
            )

    parsed_base = parse_results(render(base))
    parsed_within = parse_results(render(within))
    parsed_over = parse_results(render(over))
    parsed_changed = parse_results(render(changed_work))
    expect_summary([parsed_base] * 3, 0, "", "summary identical")
    expect_summary([parsed_base, parsed_within, parsed_base], 0, "", "summary within")
    expect_summary([parsed_base, parsed_over, parsed_base], 1, "", "summary beyond")
    expect_summary(
        [parsed_base, parsed_changed, parsed_base],
        2,
        "workload differs",
        "summary workload",
    )
    expect_summary([parsed_base], 2, "at least two", "summary single run")
    print(
        "self-test: OK (identical, within, beyond, budget, missing, workload, "
        "summary identical/within/beyond/workload/single)"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--first", help="first results markdown")
    parser.add_argument("--second", help="second results markdown")
    parser.add_argument(
        "--runs",
        nargs="+",
        metavar="RESULTS",
        help="two or more results files to summarise (median/min/max per metric)",
    )
    parser.add_argument("--budgets", default=str(DEFAULT_BUDGETS))
    parser.add_argument(
        "--default-tolerance",
        type=float,
        default=DEFAULT_TOLERANCE,
        help="tolerance for metrics without a budget (fraction; 1.0 = 2x)",
    )
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)

    if args.self_test:
        self_test()
        return 0
    if args.runs and (args.first or args.second):
        parser.error("use either --runs or --first/--second, not both")
    if not args.runs and not (args.first and args.second):
        parser.error("--first and --second are required (or use --runs / --self-test)")
    try:
        tolerances = load_budget_tolerances(Path(args.budgets))
        if args.runs:
            runs = [
                parse_results(Path(path).read_text(encoding="utf-8"))
                for path in args.runs
            ]
            summary = summarize_runs(runs, tolerances, args.default_tolerance)
            print(format_summary(summary, args.json))
            return int(summary["exit_code"])
        first = parse_results(Path(args.first).read_text(encoding="utf-8"))
        second = parse_results(Path(args.second).read_text(encoding="utf-8"))
        report = compare(first, second, tolerances, args.default_tolerance)
    except FileNotFoundError as error:
        print(f"error: {error.filename}: no such file", file=sys.stderr)
        return 2
    except InputError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(format_report(report, args.json))
    return int(report["exit_code"])


if __name__ == "__main__":
    sys.exit(main())
