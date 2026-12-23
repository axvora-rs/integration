# Benchmark documentation

Section entry point for the recorded performance and developer-experience
evidence in this repository. It routes to the documents and result files; it
does not restate their numbers.

## Purpose and scope

Authoritative for how the integration benchmark harness is run, what each
recorded result file contains, and where the regression budgets live. The
analysis of the results (tolerance policy, classification, gaps) stays in
[../performance-evidence.md](../performance-evidence.md) and
[../developer-experience.md](../developer-experience.md).

All records here share one environment unless a file states otherwise: Apple
M5 Max, 18 logical CPUs, 48 GiB RAM, macOS 27.4 (Darwin 27.4.0, arm64),
rustc/cargo 1.100.1 (20ddd0171 2026-11-25). Results from another machine are not
comparable.

## Documents

**Method and harness**

- [README.md](README.md) - Criterion suite, smoke benchmark, sustained-load
  profile, cold start, and the budget/checker workflow.

**Latest smoke, sustained and cold-start report**

- [results.md](results.md) - one harness run written on 2026-12-22T01:39:58Z by
  `cargo run -p axvora-benchmarks`; smoke, sustained load, and cold start with
  hardware, kernel, toolchain and method recorded inline.

**Verbatim runs**

- [runs/run-1.md](runs/run-1.md), [runs/run-2.md](runs/run-2.md),
  [runs/run-3.md](runs/run-3.md), [runs/run-4.md](runs/run-4.md),
  [runs/run-5.md](runs/run-5.md), [runs/run-6.md](runs/run-6.md),
  [runs/run-7.md](runs/run-7.md), [runs/run-8.md](runs/run-8.md),
  [runs/run-9.md](runs/run-9.md), [runs/run-10.md](runs/run-10.md),
  [runs/run-11.md](runs/run-11.md), [runs/run-12.md](runs/run-12.md),
  [runs/run-13.md](runs/run-13.md) - every run kept, none cherry-picked. Runs
  1-7 predate the warmup fix; runs 8-13 follow it. See
  [../performance-evidence.md](../performance-evidence.md) for why the split
  matters.

**Developer-experience results (JSON)**

- [dx-results.json](dx-results.json) - five recorded runs of each
  `dx_measure.py` mode (app, scripted tasks, deploy), written by the harness with
  hardware, tool versions, UTC timestamp and per-stage seconds.
- [dx-deploy-cold.json](dx-deploy-cold.json) - one cold-cache (`--no-cache`)
  deploy build; recorded for honesty, not used as a stable budget sample.

## Budgets and inputs

These live in the workspace `benchmarks/` package, outside `docs/`:

- [../../benchmarks/budgets.json](../../benchmarks/budgets.json) - smoke and
  sustained-load budgets derived from recorded runs.
- [../../benchmarks/dx_budgets.json](../../benchmarks/dx_budgets.json) -
  developer-experience budgets per measured operation.
- [../../benchmarks/dx_tasks.json](../../benchmarks/dx_tasks.json) - the
  deterministic scripted-task fixture (a CLI task runner, not an LLM agent).

## Related documents

- [../performance-evidence.md](../performance-evidence.md) - V-PERF-04 and
  V-EVID-06 analysis and not-covered list.
- [../developer-experience.md](../developer-experience.md) - V-DX-13 and
  V-DX-14 targets, commands and gaps.
- [../deployment-evidence.md](../deployment-evidence.md) - the Compose stack
  whose timings feed the deployment measurement.

## What these files prove and do not prove

They demonstrate, on the recorded hardware, that the harness runs, that
regression budgets are enforced by self-tested checkers, and that the recorded
spreads reproduce within the documented tolerance. They do not establish
production capacity, service-level guarantees, multi-host behavior, or results
on other hardware, and a single run demonstrates only its documented scope
(DA-V5). Treat each file as dated evidence, not an evergreen guarantee (DA-K5).
