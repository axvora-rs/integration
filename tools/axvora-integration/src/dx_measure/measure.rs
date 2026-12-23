use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::aggregate::round3;

#[derive(Debug)]
pub struct MeasurementError(pub String);

impl std::fmt::Display for MeasurementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn free_port() -> Result<u16, MeasurementError> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| MeasurementError(format!("bind: {e}")))?;
    Ok(listener
        .local_addr()
        .map_err(|e| MeasurementError(e.to_string()))?
        .port())
}

fn http_probe(url: &str, timeout: Duration) -> (Option<u16>, String) {
    // Prefer curl for a portable HTTP GET without extra crates.
    let output = Command::new("curl")
        .args([
            "-sS",
            "-m",
            &format!("{:.1}", timeout.as_secs_f64().max(0.1)),
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output();
    match output {
        Ok(out) if out.status.success() || !out.stdout.is_empty() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut lines: Vec<&str> = text.trim_end().rsplitn(2, '\n').collect();
            lines.reverse();
            if lines.len() == 1 {
                // body empty, only code?
                let code = lines[0].parse::<u16>().ok();
                return (code, String::new());
            }
            let body = lines[0];
            let code = lines[1].parse::<u16>().ok();
            let body = body.chars().take(256).collect();
            (code, body)
        }
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let code = text
                .trim()
                .lines()
                .last()
                .and_then(|l| l.parse::<u16>().ok());
            (code, String::new())
        }
        Err(_) => (None, String::new()),
    }
}

pub fn wait_for_http(
    url: &str,
    timeout_seconds: f64,
    mut process: Option<&mut Child>,
) -> Result<(f64, u16, String), MeasurementError> {
    let start = Instant::now();
    let timeout = Duration::from_secs_f64(timeout_seconds);
    let mut last: Option<u16> = None;
    while start.elapsed() < timeout {
        if let Some(child) = process.as_mut() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(MeasurementError(format!(
                    "process exited with {} before {url} answered",
                    status.code().unwrap_or(-1)
                )));
            }
        }
        let (status, body) = http_probe(url, Duration::from_secs(1));
        if let Some(code) = status {
            last = Some(code);
            if code == 200 {
                return Ok((start.elapsed().as_secs_f64(), code, body));
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    let detail = last
        .map(|c| format!(" (last status {c})"))
        .unwrap_or_default();
    Err(MeasurementError(format!(
        "{url} did not return HTTP 200 within {timeout_seconds:.0}s{detail}"
    )))
}

fn run_logged(
    command: &[String],
    cwd: &Path,
    log_path: &Path,
    timeout: f64,
    env: Option<&HashMap<String, String>>,
) -> Result<f64, MeasurementError> {
    let start = Instant::now();
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).map_err(|e| MeasurementError(e.to_string()))?;
    }
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| MeasurementError(e.to_string()))?;
    writeln!(log, "\n$ {}", command.join(" ")).ok();
    let (program, args) = command
        .split_first()
        .ok_or_else(|| MeasurementError("empty command".into()))?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::from(
            log.try_clone()
                .map_err(|e| MeasurementError(e.to_string()))?,
        ))
        .stderr(Stdio::from(
            log.try_clone()
                .map_err(|e| MeasurementError(e.to_string()))?,
        ));
    if let Some(env) = env {
        cmd.envs(env);
    }
    let mut child = cmd.spawn().map_err(|e| {
        MeasurementError(format!(
            "could not run {}: {e} (log: {})",
            command.join(" "),
            log_path.display()
        ))
    })?;
    let deadline = Duration::from_secs_f64(timeout);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let elapsed = start.elapsed().as_secs_f64();
                if !status.success() {
                    return Err(MeasurementError(format!(
                        "command exited {}: {} (log: {})",
                        status.code().unwrap_or(-1),
                        command.join(" "),
                        log_path.display()
                    )));
                }
                return Ok(elapsed);
            }
            Ok(None) if start.elapsed() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MeasurementError(format!(
                    "timed out after {timeout:.0}s: {} (log: {})",
                    command.join(" "),
                    log_path.display()
                )));
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(MeasurementError(e.to_string())),
        }
    }
}

fn stage_record(operation: &str, seconds: f64) -> Value {
    serde_json::json!({
        "operation": operation,
        "duration_ms": round3(seconds * 1000.0),
    })
}

fn terminate_process(process: &mut Child) {
    if process.try_wait().ok().flatten().is_some() {
        return;
    }
    #[cfg(unix)]
    {
        let pid = process.id();
        libc_kill_pg(pid, 2); // SIGINT
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if process.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        libc_kill_pg(pid, 15); // SIGTERM
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if process.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = process.kill();
    let _ = process.wait();
}

#[cfg(unix)]
fn libc_kill_pg(pid: u32, signal: i32) {
    // Best-effort process-group signal without linking libc explicitly:
    // use the kill command against the process group when possible.
    let _ = Command::new("kill")
        .args([format!("-{signal}"), format!("-{pid}")])
        .status();
    let _ = Command::new("kill")
        .args([format!("-{signal}"), pid.to_string()])
        .status();
}

pub fn measure_app(
    axvora: &Path,
    run_dir: &Path,
    run_index: u32,
    timeout: f64,
    keep: bool,
) -> Result<Value, MeasurementError> {
    let work = run_dir.join(format!("app-{run_index}"));
    fs::create_dir_all(&work).map_err(|e| MeasurementError(e.to_string()))?;
    let project_name = format!("dx-app-{}-{run_index}", std::process::id());
    let log_dir = run_dir.join("logs");
    let mut stages: HashMap<String, f64> = HashMap::new();
    let mut results = Vec::new();
    let project = work.join(&project_name);
    let mut process: Option<Child> = None;
    let outcome = (|| {
        stages.insert(
            "scaffold".into(),
            run_logged(
                &[
                    axvora.display().to_string(),
                    "new".into(),
                    project_name.clone(),
                    "--directory".into(),
                    ".".into(),
                ],
                &work,
                &log_dir.join(format!("app-{run_index}-new.log")),
                timeout,
                None,
            )?,
        );
        results.push(stage_record("dx/app/scaffold", stages["scaffold"]));
        stages.insert(
            "build".into(),
            run_logged(
                &[axvora.display().to_string(), "build".into()],
                &project,
                &log_dir.join(format!("app-{run_index}-build.log")),
                timeout,
                None,
            )?,
        );
        results.push(stage_record("dx/app/build", stages["build"]));
        let port = free_port()?;
        let binary = project.join("target/debug").join(&project_name);
        let server_log = File::create(log_dir.join(format!("app-{run_index}-server.log")))
            .map_err(|e| MeasurementError(e.to_string()))?;
        let mut cmd = Command::new(&binary);
        cmd.current_dir(&project)
            .env("AXVORA_LISTEN_ADDR", format!("127.0.0.1:{port}"))
            .stdout(Stdio::from(
                server_log
                    .try_clone()
                    .map_err(|e| MeasurementError(e.to_string()))?,
            ))
            .stderr(Stdio::from(server_log));
        #[cfg(unix)]
        {
            cmd.process_group(0);
        }
        process = Some(
            cmd.spawn()
                .map_err(|e| MeasurementError(format!("spawn server: {e}")))?,
        );
        let (startup, status, body) = wait_for_http(
            &format!("http://127.0.0.1:{port}/"),
            timeout,
            process.as_mut(),
        )?;
        stages.insert("startup".into(), startup);
        results.push(stage_record("dx/app/startup", startup));
        let (health_status, _) = http_probe(
            &format!("http://127.0.0.1:{port}/health/live"),
            Duration::from_secs(1),
        );
        let total = stages["scaffold"] + stages["build"] + stages["startup"];
        stages.insert("total".into(), total);
        results.push(stage_record("dx/app/total", total));
        Ok(serde_json::json!({
            "mode": "app",
            "run": run_index,
            "success": status == 200 && health_status == Some(200),
            "stages": stages.iter().map(|(k,v)| (format!("{k}_seconds"), round3(*v))).collect::<MapLike>(),
            "first_response": {"status": status, "body": body},
            "health_live_status": health_status,
            "results": results,
            "project": if keep { Some(project.display().to_string()) } else { None },
        }))
    })();
    if let Some(mut child) = process.take() {
        terminate_process(&mut child);
    }
    if !keep {
        let _ = fs::remove_dir_all(&work);
    }
    outcome
}

/// Tiny helper so we can build a JSON object from an iterator in measure_app.
struct MapLike(Vec<(String, f64)>);
impl FromIterator<(String, f64)> for MapLike {
    fn from_iter<T: IntoIterator<Item = (String, f64)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}
impl serde::Serialize for MapLike {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

fn resolve_cwd(token: &str, work: &Path, project: &Path) -> Result<PathBuf, MeasurementError> {
    match token {
        "work" => Ok(work.to_path_buf()),
        "project" => Ok(project.to_path_buf()),
        other => Err(MeasurementError(format!("unknown task cwd {other:?}"))),
    }
}

fn expand_task_value(value: &str, context: &HashMap<String, String>) -> String {
    let mut out = value.to_string();
    for (key, replacement) in context {
        out = out.replace(&format!("{{{key}}}"), replacement);
    }
    out
}

pub fn measure_tasks(
    axvora: &Path,
    run_dir: &Path,
    run_index: u32,
    timeout: f64,
    keep: bool,
    tasks_file: &Path,
) -> Result<Value, MeasurementError> {
    let document: Value = serde_json::from_str(&fs::read_to_string(tasks_file).map_err(|e| {
        MeasurementError(format!(
            "cannot read task fixture {}: {e}",
            tasks_file.display()
        ))
    })?)
    .map_err(|e| {
        MeasurementError(format!(
            "cannot read task fixture {}: {e}",
            tasks_file.display()
        ))
    })?;
    let tasks = document
        .get("tasks")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            MeasurementError(format!(
                "{}: expected a non-empty 'tasks' list",
                tasks_file.display()
            ))
        })?;
    let work = run_dir.join(format!("tasks-{run_index}"));
    fs::create_dir_all(&work).map_err(|e| MeasurementError(e.to_string()))?;
    let project_name = format!("dx-tasks-{}-{run_index}", std::process::id());
    let project = work.join(&project_name);
    let log_dir = run_dir.join("logs");
    let port = free_port()?;
    let mut context = HashMap::new();
    context.insert("axvora".into(), axvora.display().to_string());
    context.insert("project_name".into(), project_name.clone());
    context.insert(
        "python".into(),
        which_python().unwrap_or_else(|| "python3".into()),
    );
    context.insert("port".into(), port.to_string());
    let mut records = Vec::new();
    let mut results = Vec::new();
    let mut process: Option<Child> = None;
    let outcome = (|| {
        for task in tasks {
            let task_id = task
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let description = task
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(&task_id)
                .to_string();
            let kind = task
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("command");
            let cwd = resolve_cwd(
                task.get("cwd").and_then(Value::as_str).unwrap_or("project"),
                &work,
                &project,
            )?;
            let task_timeout = task
                .get("timeout_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(timeout);
            let start = Instant::now();
            let mut success = false;
            let mut detail = String::new();
            let task_result = (|| -> Result<(), MeasurementError> {
                if kind == "serve" {
                    let path = expand_task_value(
                        task.get("path").and_then(Value::as_str).unwrap_or("/"),
                        &context,
                    );
                    let request_path = expand_task_value(
                        task.get("request_path")
                            .and_then(Value::as_str)
                            .unwrap_or("/"),
                        &context,
                    );
                    let binary = project.join("target/debug").join(&project_name);
                    let server_log =
                        File::create(log_dir.join(format!("tasks-{run_index}-serve.log")))
                            .map_err(|e| MeasurementError(e.to_string()))?;
                    let mut cmd = Command::new(&binary);
                    cmd.current_dir(&project)
                        .env("AXVORA_LISTEN_ADDR", format!("127.0.0.1:{port}"))
                        .stdout(Stdio::from(
                            server_log
                                .try_clone()
                                .map_err(|e| MeasurementError(e.to_string()))?,
                        ))
                        .stderr(Stdio::from(server_log));
                    #[cfg(unix)]
                    {
                        cmd.process_group(0);
                    }
                    process = Some(
                        cmd.spawn()
                            .map_err(|e| MeasurementError(format!("spawn: {e}")))?,
                    );
                    let (startup, status, _) = wait_for_http(
                        &format!("http://127.0.0.1:{port}{path}"),
                        task_timeout,
                        process.as_mut(),
                    )?;
                    let (request_status, _) = http_probe(
                        &format!("http://127.0.0.1:{port}{request_path}"),
                        Duration::from_secs(1),
                    );
                    detail = format!(
                        "first 200 after {startup:.3}s; {request_path} -> {:?}",
                        request_status
                    );
                    success = status == 200 && request_status == Some(200);
                    if let Some(mut child) = process.take() {
                        terminate_process(&mut child);
                    }
                } else {
                    let command: Vec<String> = task
                        .get("command")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(|s| expand_task_value(s, &context)))
                        .collect();
                    if command.is_empty() {
                        return Err(MeasurementError(format!("task {task_id}: empty command")));
                    }
                    run_logged(
                        &command,
                        &cwd,
                        &log_dir.join(format!("tasks-{run_index}-{task_id}.log")),
                        task_timeout,
                        None,
                    )?;
                    success = true;
                }
                Ok(())
            })();
            if let Err(error) = task_result {
                detail = error.0;
                success = false;
            }
            let duration = start.elapsed().as_secs_f64();
            records.push(serde_json::json!({
                "id": task_id,
                "description": description,
                "kind": "scripted",
                "duration_seconds": round3(duration),
                "success": success,
                "detail": detail,
            }));
            results.push(stage_record(&format!("dx/task/{task_id}"), duration));
            if !success {
                break;
            }
        }
        Ok(serde_json::json!({
            "mode": "tasks",
            "run": run_index,
            "success": records.iter().all(|r| r.get("success").and_then(Value::as_bool) == Some(true))
                && records.len() == tasks.len(),
            "label": document.get("note").cloned().unwrap_or_else(|| Value::String(
                "Scripted CLI tasks; this is not an LLM agent.".into()
            )),
            "tasks": records,
            "results": results,
            "project": if keep { Some(project.display().to_string()) } else { None },
        }))
    })();
    if let Some(mut child) = process.take() {
        terminate_process(&mut child);
    }
    if !keep {
        let _ = fs::remove_dir_all(&work);
    }
    outcome
}

fn which_python() -> Option<String> {
    let output = Command::new("which").arg("python3").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() { None } else { Some(path) }
}

fn random_token() -> String {
    let mut bytes = [0u8; 24];
    if let Ok(mut file) = File::open("/dev/urandom") {
        let _ = file.read_exact(&mut bytes);
    } else {
        let nanos = Instant::now().elapsed().as_nanos();
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = ((nanos >> (i % 16)) as u8).wrapping_add(i as u8);
        }
    }
    // url-safe-ish base64 without padding
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as u32;
        let b = chunk.get(1).copied().unwrap_or(0) as u32;
        let c = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (a << 16) | (b << 8) | c;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        }
    }
    out
}

fn compose_environment() -> HashMap<String, String> {
    let mut map = HashMap::new();
    map.insert("STARTER_PG_PASSWORD".into(), random_token());
    map.insert("MINIO_ROOT_PASSWORD".into(), random_token());
    map
}

pub fn measure_deploy(
    run_dir: &Path,
    run_index: u32,
    timeout: f64,
    keep: bool,
    stack_dir: &Path,
    no_cache: bool,
) -> Result<Value, MeasurementError> {
    let compose_file = stack_dir.join("docker-compose.stack.yml");
    if !compose_file.is_file() {
        return Err(MeasurementError(format!(
            "missing Compose stack: {}",
            compose_file.display()
        )));
    }
    let work = run_dir.join(format!("deploy-{run_index}"));
    fs::create_dir_all(&work).map_err(|e| MeasurementError(e.to_string()))?;
    let log_dir = run_dir.join("logs");
    let project = format!("axvora-dx-{}-{run_index}", std::process::id());
    let port = free_port()?;
    let env_file = work.join("measure.env");
    {
        let mut body = String::new();
        for (key, value) in compose_environment() {
            body.push_str(&format!("{key}={value}\n"));
        }
        fs::write(&env_file, body).map_err(|e| MeasurementError(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&env_file)
                .map_err(|e| MeasurementError(e.to_string()))?
                .permissions();
            perms.set_mode(0o600);
            fs::set_permissions(&env_file, perms).ok();
        }
    }
    let override_path = work.join("override.yml");
    fs::write(
        &override_path,
        format!("services:\n  app:\n    ports: !override\n      - \"127.0.0.1:{port}:3000\"\n"),
    )
    .map_err(|e| MeasurementError(e.to_string()))?;
    let compose: Vec<String> = vec![
        "docker".into(),
        "compose".into(),
        "-p".into(),
        project.clone(),
        "--env-file".into(),
        env_file.display().to_string(),
        "-f".into(),
        compose_file.display().to_string(),
        "-f".into(),
        override_path.display().to_string(),
    ];
    let mut stages: HashMap<String, f64> = HashMap::new();
    let mut results = Vec::new();
    let outcome = (|| {
        let mut build_cmd = compose.clone();
        build_cmd.extend(["build".into(), "app".into()]);
        if no_cache {
            build_cmd.push("--no-cache".into());
        }
        stages.insert(
            "build".into(),
            run_logged(
                &build_cmd,
                stack_dir,
                &log_dir.join(format!("deploy-{run_index}-build.log")),
                timeout,
                None,
            )?,
        );
        results.push(stage_record("dx/deploy/build", stages["build"]));
        let up_start = Instant::now();
        let mut up_cmd = compose.clone();
        up_cmd.extend(["up".into(), "-d".into(), "--wait".into()]);
        stages.insert(
            "up_to_healthy".into(),
            run_logged(
                &up_cmd,
                stack_dir,
                &log_dir.join(format!("deploy-{run_index}-up.log")),
                timeout,
                None,
            )?,
        );
        results.push(stage_record(
            "dx/deploy/up-to-healthy",
            stages["up_to_healthy"],
        ));
        let (_first_request, status, body) = wait_for_http(
            &format!("http://127.0.0.1:{port}/health/live"),
            timeout,
            None,
        )?;
        let elapsed_since_up = up_start.elapsed().as_secs_f64();
        stages.insert("first_request".into(), elapsed_since_up);
        results.push(stage_record("dx/deploy/first-request", elapsed_since_up));
        let (ready_seconds, ready_status, _) =
            wait_for_http(&format!("http://127.0.0.1:{port}/ready/db"), timeout, None)?;
        results.push(stage_record(
            "dx/deploy/ready-db",
            elapsed_since_up + ready_seconds,
        ));
        let total = stages["build"] + elapsed_since_up;
        stages.insert("total".into(), total);
        results.push(stage_record("dx/deploy/total", total));
        Ok(serde_json::json!({
            "mode": "deploy",
            "run": run_index,
            "success": status == 200 && ready_status == 200,
            "stages": stages.iter().map(|(k,v)| (format!("{k}_seconds"), round3(*v))).collect::<MapLike>(),
            "first_response": {"status": status, "body": body},
            "ready_db_status": ready_status,
            "compose_project": project,
            "results": results,
            "stack": stack_dir.display().to_string(),
        }))
    })();
    let mut down = compose.clone();
    down.extend([
        "down".into(),
        "-v".into(),
        "--remove-orphans".into(),
        "--rmi".into(),
        "local".into(),
    ]);
    let cleanup = Command::new(&down[0])
        .args(&down[1..])
        .current_dir(stack_dir)
        .output();
    let cleanup_output = match cleanup {
        Ok(out) => {
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        }
        Err(e) => format!("compose down failed: {e}\n"),
    };
    let _ = fs::create_dir_all(&log_dir);
    let _ = fs::write(
        log_dir.join(format!("deploy-{run_index}-down.log")),
        cleanup_output,
    );
    let _ = fs::remove_file(&env_file);
    if !keep {
        let _ = fs::remove_dir_all(&work);
    }
    outcome
}
