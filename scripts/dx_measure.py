#!/usr/bin/env python3
"""Reproducible AXVORA developer-experience measurements.

Implements the measurement harness behind V-DX-13 ("Time to first project and
real agent tasks are measured") and the two targets of V-DX-14 ("Five-minute
first app and fifteen-minute first deployment targets").

The harness is stdlib-only. It measures, on the current machine:

* ``app``    -- scaffold with the built CLI, build, start, first HTTP 200.
* ``tasks``  -- a deterministic, scripted CLI task sequence (not an LLM agent).
* ``deploy`` -- build and bring up the reference Compose stack, then wait for
  the first healthy HTTP response.

Every run writes a machine-readable JSON document with hardware, tool
versions, timestamps and per-stage seconds. ``--runs N`` repeats the selected
mode and writes one summary with min/median/max. ``--derive-budgets`` turns
the recorded runs into regression budgets that the existing
``check_perf_budgets.py`` checker can enforce.

Usage:
    python3 scripts/dx_measure.py --axvora ../../axvora/target/debug/axvora \\
        --mode all --runs 3 --json-out docs/benchmarks/dx-results.json \\
        --derive-budgets benchmarks/dx_budgets.json

    python3 scripts/dx_measure.py --self-test
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import platform
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

SCHEMA = 1
KIND = "axvora-dx-measurement"
DEFAULT_TARGETS = {
    "time_to_first_app_seconds": 300,
    "time_to_first_deployment_seconds": 900,
}
DEFAULT_STACK = Path("examples/postgres-app")
DEFAULT_TASKS = Path("benchmarks/dx_tasks.json")


class MeasurementError(Exception):
    """A measurement could not be completed."""


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def capture(command: list[str], timeout: float = 30) -> str | None:
    try:
        completed = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if completed.returncode != 0:
        return None
    return completed.stdout.strip() or completed.stderr.strip()


def hardware_info() -> dict[str, object]:
    info: dict[str, object] = {
        "machine": platform.machine(),
        "system": platform.system(),
        "release": platform.release(),
        "python_platform": platform.platform(),
    }
    if sys.platform == "darwin":
        cpu = capture(["sysctl", "-n", "machdep.cpu.brand_string"])
        cpus = capture(["sysctl", "-n", "hw.ncpu"])
        memory = capture(["sysctl", "-n", "hw.memsize"])
        info["cpu"] = cpu
        info["logical_cpus"] = int(cpus) if cpus and cpus.isdigit() else os.cpu_count()
        if memory and memory.isdigit():
            info["memory_gib"] = round(int(memory) / 1024**3, 1)
    else:
        info["cpu"] = platform.processor() or capture(["sh", "-c", "uname -m"])
        info["logical_cpus"] = os.cpu_count()
        try:
            for line in Path("/proc/meminfo").read_text(encoding="utf-8").splitlines():
                if line.startswith("MemTotal:"):
                    info["memory_gib"] = round(int(line.split()[1]) / 1024**2, 1)
                    break
        except OSError:
            pass
    return info


def tool_versions(axvora: Path | None) -> dict[str, object]:
    versions: dict[str, object] = {}
    commands = {
        "rustc": ["rustc", "--version"],
        "cargo": ["cargo", "--version"],
        "docker": ["docker", "--version"],
        "docker_compose": ["docker", "compose", "version"],
        "python": [sys.executable, "--version"],
        "git": ["git", "--version"],
    }
    for name, command in commands.items():
        output = capture(command)
        if output:
            versions[name] = output.splitlines()[0]
    if axvora is not None:
        versions["axvora_cli"] = {
            "path": str(axvora),
            "sha256": sha256_file(axvora) if axvora.is_file() else None,
            "bytes": axvora.stat().st_size if axvora.is_file() else None,
        }
    return versions


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def http_probe(url: str, timeout: float = 1.0) -> tuple[int | None, str]:
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            return int(response.status), response.read(256).decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return int(error.code), ""
    except (urllib.error.URLError, TimeoutError, ConnectionError, OSError):
        return None, ""


def wait_for_http(
    url: str,
    timeout_seconds: float,
    interval: float = 0.1,
    process: subprocess.Popen[bytes] | None = None,
) -> tuple[float, int, str]:
    start = time.perf_counter()
    last: int | None = None
    while time.perf_counter() - start < timeout_seconds:
        if process is not None and process.poll() is not None:
            raise MeasurementError(
                f"process exited with {process.returncode} before {url} answered"
            )
        status, body = http_probe(url)
        if status is not None:
            last = status
            if status == 200:
                return time.perf_counter() - start, status, body
        time.sleep(interval)
    detail = f" (last status {last})" if last is not None else ""
    raise MeasurementError(
        f"{url} did not return HTTP 200 within {timeout_seconds:.0f}s{detail}"
    )


def run_logged(
    command: list[str],
    cwd: Path,
    log_path: Path,
    timeout: float,
    env: dict[str, str] | None = None,
) -> float:
    start = time.perf_counter()
    log_path.parent.mkdir(parents=True, exist_ok=True)
    with log_path.open("ab") as log:
        log.write(("\n$ " + " ".join(command) + "\n").encode())
        try:
            completed = subprocess.run(
                command,
                cwd=cwd,
                env=env,
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            raise MeasurementError(
                f"timed out after {timeout:.0f}s: {' '.join(command)} (log: {log_path})"
            ) from error
        except OSError as error:
            raise MeasurementError(
                f"could not run {' '.join(command)}: {error} (log: {log_path})"
            ) from error
    elapsed = time.perf_counter() - start
    if completed.returncode != 0:
        raise MeasurementError(
            f"command exited {completed.returncode}: {' '.join(command)} (log: {log_path})"
        )
    return elapsed


def stage_record(operation: str, seconds: float, unit: str = "ms") -> dict[str, object]:
    value = seconds * 1000.0 if unit == "ms" else seconds
    return {"operation": operation, "duration_ms": round(value, 3)}


def terminate_process(
    process: subprocess.Popen[bytes], grace_seconds: float = 10
) -> None:
    if process.poll() is not None:
        return
    try:
        os.killpg(process.pid, signal.SIGINT)
    except (ProcessLookupError, PermissionError, AttributeError):
        process.terminate()
    try:
        process.wait(timeout=grace_seconds)
        return
    except subprocess.TimeoutExpired:
        pass
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except (ProcessLookupError, PermissionError, AttributeError):
        process.kill()
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)


def measure_app(
    axvora: Path,
    run_dir: Path,
    run_index: int,
    timeout: float,
    keep: bool,
) -> dict[str, object]:
    work = run_dir / f"app-{run_index}"
    work.mkdir(parents=True)
    project_name = f"dx-app-{os.getpid()}-{run_index}"
    log_dir = run_dir / "logs"
    stages: dict[str, float] = {}
    results: list[dict[str, object]] = []
    project = work / project_name
    process: subprocess.Popen[bytes] | None = None
    try:
        stages["scaffold"] = run_logged(
            [str(axvora), "new", project_name, "--directory", "."],
            work,
            log_dir / f"app-{run_index}-new.log",
            timeout,
        )
        results.append(stage_record("dx/app/scaffold", stages["scaffold"]))
        stages["build"] = run_logged(
            [str(axvora), "build"],
            project,
            log_dir / f"app-{run_index}-build.log",
            timeout,
        )
        results.append(stage_record("dx/app/build", stages["build"]))
        port = free_port()
        binary = project / "target" / "debug" / project_name
        server_log = (log_dir / f"app-{run_index}-server.log").open("wb")
        try:
            process = subprocess.Popen(
                [str(binary)],
                cwd=project,
                env={**os.environ, "AXVORA_LISTEN_ADDR": f"127.0.0.1:{port}"},
                stdout=server_log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        finally:
            server_log.close()
        startup, status, body = wait_for_http(
            f"http://127.0.0.1:{port}/",
            timeout,
            process=process,
        )
        stages["startup"] = startup
        results.append(stage_record("dx/app/startup", startup))
        health_status, _ = http_probe(f"http://127.0.0.1:{port}/health/live")
        stages["total"] = stages["scaffold"] + stages["build"] + stages["startup"]
        results.append(stage_record("dx/app/total", stages["total"]))
        return {
            "mode": "app",
            "run": run_index,
            "success": status == 200 and health_status == 200,
            "stages": {
                f"{name}_seconds": round(value, 3) for name, value in stages.items()
            },
            "first_response": {"status": status, "body": body},
            "health_live_status": health_status,
            "results": results,
            "project": str(project) if keep else None,
        }
    finally:
        if process is not None:
            terminate_process(process)
        if not keep:
            shutil.rmtree(work, ignore_errors=True)


def resolve_cwd(token: str, work: Path, project: Path) -> Path:
    if token == "work":
        return work
    if token == "project":
        return project
    raise MeasurementError(f"unknown task cwd {token!r}")


def expand_task_value(value: str, context: dict[str, str]) -> str:
    for key, replacement in context.items():
        value = value.replace("{" + key + "}", replacement)
    return value


def measure_tasks(
    axvora: Path,
    run_dir: Path,
    run_index: int,
    timeout: float,
    keep: bool,
    tasks_file: Path,
) -> dict[str, object]:
    try:
        document = json.loads(tasks_file.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise MeasurementError(
            f"cannot read task fixture {tasks_file}: {error}"
        ) from error
    tasks = document.get("tasks")
    if not isinstance(tasks, list) or not tasks:
        raise MeasurementError(f"{tasks_file}: expected a non-empty 'tasks' list")
    work = run_dir / f"tasks-{run_index}"
    work.mkdir(parents=True)
    project_name = f"dx-tasks-{os.getpid()}-{run_index}"
    project = work / project_name
    log_dir = run_dir / "logs"
    port = free_port()
    context = {
        "axvora": str(axvora),
        "project_name": project_name,
        "python": sys.executable,
        "port": str(port),
    }
    records: list[dict[str, object]] = []
    results: list[dict[str, object]] = []
    process: subprocess.Popen[bytes] | None = None
    try:
        for task in tasks:
            task_id = str(task.get("id"))
            description = str(task.get("description", task_id))
            kind = str(task.get("type", "command"))
            cwd = resolve_cwd(str(task.get("cwd", "project")), work, project)
            task_timeout = float(task.get("timeout_seconds", timeout))
            start = time.perf_counter()
            success = False
            detail = ""
            try:
                if kind == "serve":
                    path = expand_task_value(str(task.get("path", "/")), context)
                    request_path = expand_task_value(
                        str(task.get("request_path", "/")), context
                    )
                    binary = project / "target" / "debug" / project_name
                    server_log = (log_dir / f"tasks-{run_index}-serve.log").open("wb")
                    try:
                        process = subprocess.Popen(
                            [str(binary)],
                            cwd=project,
                            env={
                                **os.environ,
                                "AXVORA_LISTEN_ADDR": f"127.0.0.1:{port}",
                            },
                            stdout=server_log,
                            stderr=subprocess.STDOUT,
                            start_new_session=True,
                        )
                    finally:
                        server_log.close()
                    startup, status, _ = wait_for_http(
                        f"http://127.0.0.1:{port}{path}",
                        task_timeout,
                        process=process,
                    )
                    request_status, _ = http_probe(
                        f"http://127.0.0.1:{port}{request_path}"
                    )
                    detail = (
                        f"first 200 after {startup:.3f}s; "
                        f"{request_path} -> {request_status}"
                    )
                    success = status == 200 and request_status == 200
                    terminate_process(process)
                    process = None
                else:
                    command = [
                        expand_task_value(str(part), context)
                        for part in task.get("command", [])
                    ]
                    if not command:
                        raise MeasurementError(f"task {task_id}: empty command")
                    run_logged(
                        command,
                        cwd,
                        log_dir / f"tasks-{run_index}-{task_id}.log",
                        task_timeout,
                    )
                    success = True
            except MeasurementError as error:
                detail = str(error)
            duration = time.perf_counter() - start
            records.append(
                {
                    "id": task_id,
                    "description": description,
                    "kind": "scripted",
                    "duration_seconds": round(duration, 3),
                    "success": success,
                    "detail": detail,
                }
            )
            results.append(stage_record(f"dx/task/{task_id}", duration))
            if not success:
                break
        return {
            "mode": "tasks",
            "run": run_index,
            "success": all(record["success"] for record in records)
            and len(records) == len(tasks),
            "label": document.get(
                "note", "Scripted CLI tasks; this is not an LLM agent."
            ),
            "tasks": records,
            "results": results,
            "project": str(project) if keep else None,
        }
    finally:
        if process is not None:
            terminate_process(process)
        if not keep:
            shutil.rmtree(work, ignore_errors=True)


def compose_environment() -> dict[str, str]:
    """Disposable credentials for the reference stack.

    They are generated per run, written only to a mode-0600 file inside the
    temporary directory, and never printed or stored in the result document.
    """
    import secrets

    return {
        "STARTER_PG_PASSWORD": secrets.token_urlsafe(24),
        "MINIO_ROOT_PASSWORD": secrets.token_urlsafe(24),
    }


def measure_deploy(
    run_dir: Path,
    run_index: int,
    timeout: float,
    keep: bool,
    stack_dir: Path,
    no_cache: bool = False,
) -> dict[str, object]:
    compose_file = stack_dir / "docker-compose.stack.yml"
    if not compose_file.is_file():
        raise MeasurementError(f"missing Compose stack: {compose_file}")
    work = run_dir / f"deploy-{run_index}"
    work.mkdir(parents=True)
    log_dir = run_dir / "logs"
    project = f"axvora-dx-{os.getpid()}-{run_index}"
    port = free_port()
    env_file = work / "measure.env"
    env_file.write_text(
        "".join(f"{key}={value}\n" for key, value in compose_environment().items()),
        encoding="utf-8",
    )
    env_file.chmod(0o600)
    override = work / "override.yml"
    override.write_text(
        f'services:\n  app:\n    ports: !override\n      - "127.0.0.1:{port}:3000"\n',
        encoding="utf-8",
    )
    compose = [
        "docker",
        "compose",
        "-p",
        project,
        "--env-file",
        str(env_file),
        "-f",
        str(compose_file),
        "-f",
        str(override),
    ]
    stages: dict[str, float] = {}
    results: list[dict[str, object]] = []
    try:
        stages["build"] = run_logged(
            compose + ["build", "app"] + (["--no-cache"] if no_cache else []),
            stack_dir,
            log_dir / f"deploy-{run_index}-build.log",
            timeout,
        )
        results.append(stage_record("dx/deploy/build", stages["build"]))
        up_start = time.perf_counter()
        stages["up_to_healthy"] = run_logged(
            compose + ["up", "-d", "--wait"],
            stack_dir,
            log_dir / f"deploy-{run_index}-up.log",
            timeout,
        )
        results.append(stage_record("dx/deploy/up-to-healthy", stages["up_to_healthy"]))
        first_request, status, body = wait_for_http(
            f"http://127.0.0.1:{port}/health/live",
            timeout,
        )
        elapsed_since_up = time.perf_counter() - up_start
        stages["first_request"] = elapsed_since_up
        results.append(stage_record("dx/deploy/first-request", elapsed_since_up))
        ready_seconds, ready_status, _ = wait_for_http(
            f"http://127.0.0.1:{port}/ready/db",
            timeout,
        )
        results.append(
            stage_record("dx/deploy/ready-db", elapsed_since_up + ready_seconds)
        )
        stages["total"] = stages["build"] + elapsed_since_up
        results.append(stage_record("dx/deploy/total", stages["total"]))
        return {
            "mode": "deploy",
            "run": run_index,
            "success": status == 200 and ready_status == 200,
            "stages": {
                f"{name}_seconds": round(value, 3) for name, value in stages.items()
            },
            "first_response": {"status": status, "body": body},
            "ready_db_status": ready_status,
            "compose_project": project,
            "results": results,
            "stack": str(stack_dir),
        }
    finally:
        try:
            cleanup = subprocess.run(
                compose + ["down", "-v", "--remove-orphans", "--rmi", "local"],
                cwd=stack_dir,
                capture_output=True,
                text=True,
                timeout=max(120, timeout),
                check=False,
            )
            cleanup_output = (cleanup.stdout or "") + (cleanup.stderr or "")
        except (OSError, subprocess.TimeoutExpired) as error:
            cleanup_output = f"compose down failed: {error}\n"
        (log_dir / f"deploy-{run_index}-down.log").write_text(
            cleanup_output, encoding="utf-8"
        )
        # Never leave the disposable credentials behind, even with --keep.
        env_file.unlink(missing_ok=True)
        if not keep:
            shutil.rmtree(work, ignore_errors=True)


def aggregate(values: list[float]) -> dict[str, object]:
    ordered = sorted(values)
    count = len(ordered)
    if count == 0:
        raise MeasurementError("cannot aggregate an empty sample")
    if count % 2:
        median = ordered[count // 2]
    else:
        median = (ordered[count // 2 - 1] + ordered[count // 2]) / 2
    return {
        "count": count,
        "min": round(ordered[0], 3),
        "median": round(median, 3),
        "max": round(ordered[-1], 3),
        "values": [round(value, 3) for value in values],
    }


def aggregate_runs(runs: list[dict[str, object]]) -> dict[str, dict[str, object]]:
    samples: dict[str, list[float]] = {}
    for run in runs:
        for record in run.get("results", []):  # type: ignore[union-attr]
            samples.setdefault(str(record["operation"]), []).append(
                float(record["duration_ms"])
            )
    return {
        operation: aggregate(values) for operation, values in sorted(samples.items())
    }


def target_report(
    runs: list[dict[str, object]], targets: dict[str, int]
) -> dict[str, object]:
    report: dict[str, object] = {}
    app_limit = targets["time_to_first_app_seconds"]
    deploy_limit = targets["time_to_first_deployment_seconds"]
    app_totals = [
        run["stages"]["total_seconds"]  # type: ignore[index]
        for run in runs
        if run.get("mode") == "app" and run.get("success")
    ]
    deploy_totals = [
        run["stages"]["total_seconds"]  # type: ignore[index]
        for run in runs
        if run.get("mode") == "deploy" and run.get("success")
    ]
    if app_totals:
        worst = max(app_totals)
        report["time_to_first_app"] = {
            "limit_seconds": app_limit,
            "worst_measured_seconds": worst,
            "pass": worst <= app_limit,
        }
    if deploy_totals:
        worst = max(deploy_totals)
        report["time_to_first_deployment"] = {
            "limit_seconds": deploy_limit,
            "worst_measured_seconds": worst,
            "pass": worst <= deploy_limit,
        }
    return report


def round_up_tolerance(value: float) -> float:
    return math.ceil(value * 1000.0) / 1000.0


def derive_budgets(
    aggregates: dict[str, dict[str, object]],
    hardware_id: str,
    targets: dict[str, int],
    existing: dict[str, object] | None = None,
) -> dict[str, object]:
    entries: list[dict[str, object]] = []
    excluded: list[dict[str, object]] = []
    prior: dict[str, list[float]] = {}
    if existing:
        for entry in existing.get("budgets", []):  # type: ignore[union-attr]
            if entry.get("metric") == "duration_ms" and entry.get("observed"):
                prior[str(entry["operation"])] = [
                    float(value) for value in entry["observed"]
                ]
    for operation, stats in aggregates.items():
        values = prior.get(operation, []) + [
            float(value)
            for value in stats["values"]  # type: ignore[index]
        ]
        best = min(values)
        worst = max(values)
        if worst <= best:
            excluded.append(
                {
                    "operation": operation,
                    "metrics": ["duration_ms"],
                    "reason": "zero observed spread; no tolerance can be derived from evidence",
                }
            )
            continue
        entries.append(
            {
                "operation": operation,
                "metric": "duration_ms",
                "unit": "ms",
                "direction": "higher_is_worse",
                "observed": [round(value, 3) for value in values],
                "baseline": round(best, 3),
                "tolerance": round_up_tolerance(worst / best - 1.0),
                "hardware": hardware_id,
            }
        )
    budget: dict[str, object] = {
        "schema": 1,
        "requirement": ["V-DX-13", "V-DX-14"],
        "description": (
            "DX regression budgets derived from recorded dx_measure.py runs. "
            "baseline is the best observed value and tolerance is the observed "
            "run-to-run spread rounded up, so the threshold is the worst "
            "observed run. A fresh run is a regression only when it is worse "
            "than anything already recorded on this hardware."
        ),
        "targets_seconds": targets,
        "hardware_id": hardware_id,
        "budgets": entries,
        "excluded": excluded,
    }
    if existing:
        known = {entry["operation"] for entry in entries}
        for entry in existing.get("budgets", []):  # type: ignore[union-attr]
            if entry.get("operation") not in known:
                entries.append(entry)
        budget["budgets"] = entries
    return budget


def build_document(
    mode: str,
    run: int,
    axvora: Path | None,
    hardware: dict[str, object],
    tools: dict[str, object],
    measurement: dict[str, object],
    targets: dict[str, int],
) -> dict[str, object]:
    return {
        "schema": SCHEMA,
        "kind": KIND,
        "generated_at": utc_now(),
        "mode": mode,
        "run": run,
        "hardware": hardware,
        "tools": tools,
        "targets_seconds": targets,
        **measurement,
    }


def self_test() -> int:
    failures = 0

    def check(name: str, condition: bool) -> None:
        nonlocal failures
        status = "PASS" if condition else "FAIL"
        print(f"  {status}: {name}")
        if not condition:
            failures += 1

    print("DX measurement self-test")
    stats = aggregate([0.040, 0.050, 0.045])
    check("median of three", stats["median"] == 0.045)
    check("min of three", stats["min"] == 0.040)
    check("max of three", stats["max"] == 0.050)
    even = aggregate([10.0, 20.0])
    check("median of two is the mean", even["median"] == 15.0)

    budgets = derive_budgets(
        {"dx/test/op": aggregate([100.0, 120.0, 110.0])},
        "test-hardware",
        DEFAULT_TARGETS,
    )
    entry = budgets["budgets"][0]  # type: ignore[index]
    check("baseline is the best value", entry["baseline"] == 100.0)
    check("tolerance covers the worst value", entry["tolerance"] == 0.2)
    zero = derive_budgets(
        {"dx/test/zero": aggregate([5.0, 5.0])}, "test-hardware", DEFAULT_TARGETS
    )
    check("zero spread is excluded", not zero["budgets"] and bool(zero["excluded"]))

    # A local HTTP server proves the readiness poller accepts 200 and rejects
    # a wrong status without any external service.
    import http.server
    import threading

    class Handler(http.server.BaseHTTPRequestHandler):
        status = 200

        def do_GET(self) -> None:  # noqa: N802
            self.send_response(self.status)
            self.end_headers()
            self.wfile.write(b"ok")

        def log_message(self, *args: object) -> None:
            return

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    url = f"http://127.0.0.1:{server.server_address[1]}/"
    try:
        elapsed, status, body = wait_for_http(url, 5)
        check(
            "readiness poller accepts 200",
            status == 200 and body == "ok" and elapsed >= 0,
        )
        Handler.status = 503
        try:
            wait_for_http(url, 0.4)
            rejected = False
        except MeasurementError:
            rejected = True
        check("readiness poller rejects 503", rejected)
    finally:
        server.shutdown()
        server.server_close()
    print(
        f"\nSelf-test {'passed' if not failures else 'FAILED'}: {failures} failure(s)"
    )
    return 0 if not failures else 1


def resolve_default(base: Path, value: str) -> Path:
    path = Path(value)
    return path if path.is_absolute() else (base / path).resolve()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--axvora",
        default=os.environ.get("AXVORA_CLI"),
        help="axvora CLI binary (default: AXVORA_CLI, ../axvora/target/debug/axvora or PATH)",
    )
    parser.add_argument(
        "--mode",
        choices=("app", "tasks", "deploy", "all"),
        default="app",
        help="what to measure (default: app)",
    )
    parser.add_argument("--runs", type=int, default=1, help="repeat the mode N times")
    parser.add_argument(
        "--timeout", type=float, default=900, help="per-stage timeout seconds"
    )
    parser.add_argument("--work-dir", help="parent directory for run outputs")
    parser.add_argument(
        "--keep", action="store_true", help="keep temporary projects and logs"
    )
    parser.add_argument(
        "--no-cache",
        action="store_true",
        help="force a cold Docker build for deploy mode",
    )
    parser.add_argument(
        "--stack-dir", help="Compose reference stack (default: examples/postgres-app)"
    )
    parser.add_argument(
        "--tasks-file", help="scripted task fixture (default: benchmarks/dx_tasks.json)"
    )
    parser.add_argument("--json-out", help="write the summary document here")
    parser.add_argument("--budgets", help="budgets JSON to check every run against")
    parser.add_argument(
        "--derive-budgets", help="write budgets derived from these runs"
    )
    parser.add_argument(
        "--self-test", action="store_true", help="run the harness's own tests"
    )
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if args.runs < 1:
        parser.error("--runs must be at least 1")

    script_dir = Path(__file__).resolve().parent
    integration = script_dir.parent
    root = integration.parent

    if args.axvora:
        axvora = Path(args.axvora).expanduser().resolve()
    elif (root / "axvora" / "target" / "debug" / "axvora").is_file():
        axvora = root / "axvora" / "target" / "debug" / "axvora"
    else:
        found = shutil.which("axvora")
        if not found:
            parser.error("no axvora CLI found; pass --axvora or set AXVORA_CLI")
        axvora = Path(found).resolve()
    if not axvora.is_file():
        parser.error(f"axvora CLI is not a file: {axvora}")

    stack_dir = resolve_default(
        integration,
        args.stack_dir if args.stack_dir else str(DEFAULT_STACK),
    )
    tasks_file = resolve_default(
        integration,
        args.tasks_file if args.tasks_file else str(DEFAULT_TASKS),
    )

    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    work_root = (
        Path(args.work_dir).expanduser().resolve()
        if args.work_dir
        else Path(tempfile.mkdtemp(prefix=f"axvora-dx-{stamp}-"))
    )
    work_root.mkdir(parents=True, exist_ok=True)
    run_dir = work_root / f"runs-{stamp}"
    run_dir.mkdir(parents=True, exist_ok=True)

    hardware = hardware_info()
    tools = tool_versions(axvora)
    targets = DEFAULT_TARGETS
    modes = ["app", "tasks", "deploy"] if args.mode == "all" else [args.mode]
    documents: list[dict[str, object]] = []
    exit_code = 0
    try:
        for run in range(1, args.runs + 1):
            for mode in modes:
                print(f"[run {run}/{args.runs}] {mode}", file=sys.stderr)
                try:
                    if mode == "app":
                        measurement = measure_app(
                            axvora, run_dir, run, args.timeout, args.keep
                        )
                    elif mode == "tasks":
                        measurement = measure_tasks(
                            axvora,
                            run_dir,
                            run,
                            args.timeout,
                            args.keep,
                            tasks_file,
                        )
                    else:
                        measurement = measure_deploy(
                            run_dir,
                            run,
                            args.timeout,
                            args.keep,
                            stack_dir,
                            args.no_cache,
                        )
                except MeasurementError as error:
                    exit_code = 1
                    measurement = {
                        "mode": mode,
                        "run": run,
                        "success": False,
                        "error": str(error),
                        "results": [],
                    }
                document = build_document(
                    mode, run, axvora, hardware, tools, measurement, targets
                )
                documents.append(document)
                raw_path = run_dir / f"{mode}-{run}.json"
                raw_path.write_text(
                    json.dumps(document, indent=2) + "\n", encoding="utf-8"
                )
                if not document.get("success"):
                    exit_code = 1
    finally:
        aggregates = aggregate_runs(documents)
        summary: dict[str, object] = {
            "schema": SCHEMA,
            "kind": f"{KIND}-summary",
            "generated_at": utc_now(),
            "hardware": hardware,
            "tools": tools,
            "targets_seconds": targets,
            "runs": documents,
            "aggregates": aggregates,
            "targets": target_report(documents, targets),
            "results": [
                {"operation": operation, "duration_ms": stats["median"]}
                for operation, stats in aggregates.items()
            ],
        }
        if args.json_out:
            output = Path(args.json_out)
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
            print(f"summary: {output}", file=sys.stderr)
        if args.derive_budgets:
            budget_path = Path(args.derive_budgets)
            existing = None
            if budget_path.is_file():
                existing = json.loads(budget_path.read_text(encoding="utf-8"))
            hardware_id = (
                (
                    f"{hardware.get('cpu', 'unknown')}-{hardware.get('system', '')}-"
                    f"{hardware.get('release', '')}"
                )
                .replace(" ", "-")
                .lower()
            )
            budget = derive_budgets(aggregates, hardware_id, targets, existing)
            budget_path.parent.mkdir(parents=True, exist_ok=True)
            budget_path.write_text(
                json.dumps(budget, indent=2) + "\n", encoding="utf-8"
            )
            print(f"budgets: {budget_path}", file=sys.stderr)
        if args.budgets:
            sys.path.insert(0, str(script_dir))
            import check_perf_budgets

            budgets = check_perf_budgets.load_budgets(Path(args.budgets))
            for document in documents:
                if not document.get("results"):
                    continue
                text = json.dumps(document)
                measured = set(check_perf_budgets.parse_results(text))
                applicable = [
                    entry for entry in budgets if str(entry["operation"]) in measured
                ]
                if not applicable:
                    continue
                try:
                    report = check_perf_budgets.evaluate(text, applicable)
                except check_perf_budgets.InputError as error:
                    print(f"budget check error: {error}", file=sys.stderr)
                    exit_code = 2
                    continue
                json_report = check_perf_budgets.format_report(report, False)
                print(json_report)
                if int(report["exit_code"]) != 0:
                    exit_code = 1
        if not args.keep:
            shutil.rmtree(work_root, ignore_errors=True)
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
