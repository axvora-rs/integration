//! Reproducible benchmark suite for AXVORA.
//!
//! Measures HTTP, database, messaging, jobs, transfer, crypto, and resilience
//! operations and writes structured results with p50/p95/p99 latency.
//!
//! Beyond the fixed-iteration smoke benchmark it runs a sustained HTTP load
//! profile (bounded concurrency, warmup, fixed duration) that records latency
//! percentiles, throughput, CPU usage and peak RSS, and it measures cold-start
//! latency of a fresh server process. See `docs/benchmarks/README.md`.

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream as StdTcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use axvora::{
    Axvora, HttpService, RunningAxvora, Service, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};
use axvora_crypto::{SignatureAlgorithm, SignatureProvider, ml_dsa::MlDsaSignatureProvider};
use axvora_db::{DatabaseConfig, DatabaseId, DatabaseProvider, sqlite::SqliteProvider};
use axvora_jobs::{Job, JobQueue, sql::sqlite::Store as JobStore};
use axvora_messaging::{Outbox, OutboxMessage, sql::sqlite::Store as MsgStore};
use axvora_resilience::{KeyedRateLimiter, RateLimitConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Bounded concurrency for the sustained load profile.
const SUSTAINED_CONCURRENCY: usize = 8;
/// Warmup before the sustained measurement starts (discarded samples).
const SUSTAINED_WARMUP: Duration = Duration::from_millis(500);
/// Fixed measurement window for the sustained load profile.
const SUSTAINED_DURATION: Duration = Duration::from_secs(3);
/// How often the resource monitor samples CPU time and RSS.
const RESOURCE_SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
/// Hidden argument that turns the binary into a cold-start server child.
const COLD_START_FLAG: &str = "--cold-start-server";
/// Cold-start runs; a single process launch is too noisy to report alone.
const COLD_START_RUNS: usize = 3;
/// Discarded warmup iterations before each smoke measurement. Without them the
/// first iteration pays one-time costs (TCP/server startup, first SQLite
/// statement, first signature) and inflates the tail percentiles.
const SMOKE_WARMUP: usize = 10;
/// Extra discarded warmup for short loopback TCP connect/close cycles, where a
/// single scheduler hiccup otherwise dominates a 100-sample smoke run.
const HTTP_SMOKE_WARMUP: usize = 50;
/// Measured HTTP smoke iterations. Larger than the historical 100 so p95/p99
/// are not single-sample noise under Connection: close on loopback, but short
/// enough that ephemeral-port TIME_WAIT buildup does not inflate the tail.
const HTTP_SMOKE_ITERATIONS: usize = 200;
/// Extra discarded warmup for ML-DSA so P-core frequency and instruction cache
/// settle before the measured window (tight V-PERF-04 p50 tolerance is 8.3%).
const CRYPTO_SMOKE_WARMUP: usize = 50;
/// Measured ML-DSA sign+verify iterations. p99 at n=100 is nearly the max
/// sample; n=500 keeps cryptographic timing variance inside documented ratios.
const CRYPTO_SMOKE_ITERATIONS: usize = 500;
/// Brief pause after the HTTP server accepts so the accept path and runtime
/// are past the first-packet tax before warmup samples begin.
const HTTP_SERVER_SETTLE: Duration = Duration::from_millis(50);

struct BenchmarkService;

#[async_trait]
impl Service for BenchmarkService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new("bench").unwrap_or_else(|e| panic!("{e}"));
        ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"))
    }
}

impl HttpService for BenchmarkService {
    fn router(&self) -> Router {
        Router::new().route("/ping", get(|| async { "pong" }))
    }
}

#[derive(Clone, Debug, serde::Serialize)]
struct BenchmarkResult {
    name: String,
    iterations: usize,
    duration_ms: f64,
    throughput_ops_per_sec: f64,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
}

/// Sustained-load result: latency percentiles, throughput and resources.
#[derive(Clone, Debug)]
struct SustainedResult {
    name: String,
    concurrency: usize,
    warmup_ms: f64,
    duration_ms: f64,
    iterations: usize,
    throughput_ops_per_sec: f64,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    cpu_percent: Option<f64>,
    peak_rss_mib: Option<f64>,
    resource_samples: Option<usize>,
}

/// Cold-start result over several fresh-process launches.
#[derive(Clone, Debug)]
struct StartupResult {
    name: String,
    runs: usize,
    min_ms: f64,
    median_ms: f64,
    max_ms: f64,
}

fn calculate_percentiles(mut latencies: Vec<Duration>) -> (f64, f64, f64) {
    if latencies.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    latencies.sort();
    let n = latencies.len();
    let as_micros = |latency: Duration| latency.as_secs_f64() * 1_000_000.0;
    let p50 = as_micros(latencies[n * 50 / 100]);
    let p95 = as_micros(latencies[(n * 95 / 100).min(n - 1)]);
    let p99 = as_micros(latencies[(n * 99 / 100).min(n - 1)]);
    (p50, p95, p99)
}

/// Build the ping service, serve it on an ephemeral loopback port and return
/// the running application, its address and the serving task.
async fn start_ping_server()
-> Result<(RunningAxvora, SocketAddr, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>> {
    let app = Axvora::builder()
        .application_name("bench-http")
        .register_http(BenchmarkService)
        .build()?;
    #[cfg(axvora_local_source)]
    let app = app;
    let running = app.start().await?;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let router = running.router();
    let server = tokio::spawn(async move {
        let _ = axvora::axum::serve(listener, router).await;
    });
    Ok((running, address, server))
}

/// One loopback HTTP GET /ping on a fresh connection.
async fn http_ping(address: SocketAddr) -> std::io::Result<()> {
    let mut stream = tokio::net::TcpStream::connect(address).await?;
    let request = format!("GET /ping HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    // Keep the response live so the read cannot be optimized away.
    std::hint::black_box(response.len());
    Ok(())
}

async fn bench_http() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let (running, address, server) = start_ping_server().await?;
    tokio::time::sleep(HTTP_SERVER_SETTLE).await;

    for _ in 0..HTTP_SMOKE_WARMUP {
        http_ping(address).await?;
    }

    let iterations = HTTP_SMOKE_ITERATIONS;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for _ in 0..iterations {
        let start = Instant::now();
        http_ping(address).await?;
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    server.abort();
    #[cfg(axvora_local_source)]
    let running = running;
    running.shutdown().await?;

    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "HTTP GET /ping (loopback TCP)".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

/// Drive `concurrency` workers against the ping endpoint until `duration`
/// elapses, returning one latency sample per completed request.
async fn http_load(
    address: SocketAddr,
    concurrency: usize,
    duration: Duration,
) -> std::io::Result<Vec<Duration>> {
    let deadline = Instant::now() + duration;
    let mut workers = Vec::with_capacity(concurrency);
    for _ in 0..concurrency {
        workers.push(tokio::spawn(async move {
            let request =
                format!("GET /ping HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
            let mut latencies = Vec::new();
            while Instant::now() < deadline {
                let start = Instant::now();
                let mut stream = tokio::net::TcpStream::connect(address).await?;
                stream.write_all(request.as_bytes()).await?;
                let mut response = Vec::new();
                stream.read_to_end(&mut response).await?;
                latencies.push(start.elapsed());
            }
            Ok::<_, std::io::Error>(latencies)
        }));
    }

    let mut latencies = Vec::new();
    for worker in workers {
        let batch = worker
            .await
            .map_err(|error| std::io::Error::other(error.to_string()))??;
        latencies.extend(batch);
    }
    Ok(latencies)
}

/// Sustained HTTP load with warmup, recording percentiles, throughput, CPU and
/// peak RSS.
async fn bench_http_sustained() -> Result<SustainedResult, Box<dyn std::error::Error>> {
    let (running, address, server) = start_ping_server().await?;

    let warmup_started = Instant::now();
    let _ = http_load(address, SUSTAINED_CONCURRENCY, SUSTAINED_WARMUP).await?;
    let warmup_ms = warmup_started.elapsed().as_secs_f64() * 1000.0;

    let monitor = ResourceMonitor::start(RESOURCE_SAMPLE_INTERVAL);
    let measured_started = Instant::now();
    let latencies = http_load(address, SUSTAINED_CONCURRENCY, SUSTAINED_DURATION).await?;
    let elapsed = measured_started.elapsed();
    let resources = monitor.finish();

    server.abort();
    #[cfg(axvora_local_source)]
    let running = running;
    running.shutdown().await?;

    let iterations = latencies.len();
    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(SustainedResult {
        name: format!("HTTP GET /ping (sustained, concurrency {SUSTAINED_CONCURRENCY})"),
        concurrency: SUSTAINED_CONCURRENCY,
        warmup_ms,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        iterations,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
        cpu_percent: resources.as_ref().map(|summary| summary.cpu_percent),
        peak_rss_mib: resources
            .as_ref()
            .map(|summary| summary.peak_rss_bytes as f64 / (1024.0 * 1024.0)),
        resource_samples: resources.as_ref().map(|summary| summary.samples),
    })
}

async fn bench_db_sqlite() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let config = DatabaseConfig::new(DatabaseId::new("bench-db")?, "sqlite::memory:")?;
    let engine = SqliteProvider.connect(&config).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::sqlite::SqliteDatabase>()
        .ok_or("expected sqlite database handle")?;

    sqlx::query("CREATE TABLE bench_items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .execute(database.pool())
        .await?;

    for i in 0..SMOKE_WARMUP {
        sqlx::query("INSERT INTO bench_items (name) VALUES (?)")
            .bind(format!("warmup_{i}"))
            .execute(database.pool())
            .await?;
    }

    let iterations = 200;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        let start = Instant::now();
        sqlx::query("INSERT INTO bench_items (name) VALUES (?)")
            .bind(format!("item_{i}"))
            .execute(database.pool())
            .await?;
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    engine.shutdown().await;

    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "SQLite IN-MEMORY INSERT".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

async fn bench_messaging() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await?;
    let store = MsgStore::new(pool);
    store.install().await?;

    for i in 0..SMOKE_WARMUP {
        let msg = OutboxMessage::new("bench.warmup", serde_json::json!({"seq": i}));
        store.enqueue(msg).await?;
    }

    let iterations = 150;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        let start = Instant::now();
        let msg = OutboxMessage::new("bench.event", serde_json::json!({"seq": i}));
        store.enqueue(msg).await?;
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "Transactional Outbox Enqueue".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

async fn bench_jobs() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await?;
    let store = JobStore::new(pool);
    store.install().await?;

    for i in 0..SMOKE_WARMUP {
        let job = Job::new("bench_warmup", serde_json::json!({"idx": i}));
        store.enqueue(job).await?;
        let claimed = store.claim("worker_1", 1, Duration::from_secs(30)).await?;
        assert_eq!(claimed.len(), 1);
        store.complete(claimed[0].id).await?;
    }

    let iterations = 100;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        let start = Instant::now();
        let job = Job::new("bench_task", serde_json::json!({"idx": i}));
        store.enqueue(job).await?;
        let claimed = store.claim("worker_1", 1, Duration::from_secs(30)).await?;
        assert_eq!(claimed.len(), 1);
        store.complete(claimed[0].id).await?;
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "Durable Job Lifecycle (enqueue+claim+complete)".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

fn bench_crypto_ml_dsa() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let provider = MlDsaSignatureProvider::generate(SignatureAlgorithm::MlDsa44)?;
    // Fixed-size payloads avoid allocator noise in the measured path; only the
    // trailing counter bytes change so each message still differs.
    let mut message = [0_u8; 64];
    message[..24].copy_from_slice(b"axvora-ml-dsa-bench-msg:");

    for i in 0..CRYPTO_SMOKE_WARMUP {
        message[24..32].copy_from_slice(&(i as u64).to_le_bytes());
        let signature = provider.sign(&message)?;
        provider.verify(&message, &signature)?;
        std::hint::black_box(signature.len());
    }

    let iterations = CRYPTO_SMOKE_ITERATIONS;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        message[24..32].copy_from_slice(&(i as u64).to_le_bytes());
        let start = Instant::now();
        let signature = provider.sign(std::hint::black_box(&message))?;
        provider.verify(
            std::hint::black_box(&message),
            std::hint::black_box(&signature),
        )?;
        std::hint::black_box(signature.len());
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "Post-Quantum ML-DSA-44 (sign + verify)".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

fn bench_resilience_rate_limiter() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let limiter = KeyedRateLimiter::new(RateLimitConfig {
        capacity: 1000,
        refill_per_second: 1000.0,
        max_keys: 10,
    })?;
    for i in 0..SMOKE_WARMUP {
        let key = format!("tenant_{}", i % 10);
        let decision = limiter.check(key)?;
        assert!(decision.allowed);
    }

    let iterations = 500;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        let start = Instant::now();
        let key = format!("tenant_{}", i % 10);
        let decision = limiter.check(key)?;
        assert!(decision.allowed);
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    let (p50, p95, p99) = calculate_percentiles(latencies);
    Ok(BenchmarkResult {
        name: "Resilience Token-Bucket Rate Limiter".to_owned(),
        iterations,
        duration_ms: elapsed.as_secs_f64() * 1000.0,
        throughput_ops_per_sec: iterations as f64 / elapsed.as_secs_f64(),
        p50_us: p50,
        p95_us: p95,
        p99_us: p99,
    })
}

/// One resource sample of the current process.
#[derive(Clone, Copy, Debug)]
struct ResourceSnapshot {
    cpu_time: Duration,
    rss_bytes: u64,
}

/// Aggregated resources over one measured window.
#[derive(Clone, Copy, Debug)]
struct ResourceSummary {
    cpu_percent: f64,
    peak_rss_bytes: u64,
    samples: usize,
}

/// Samples CPU time and RSS on a background thread while the load runs.
///
/// Uses `ps -o rss= -o time= -p <pid>` so the harness needs no extra
/// dependency (and no `unsafe` FFI). CPU percent is process-wide: 100% is one
/// fully busy core, so multi-threaded work can exceed it.
struct ResourceMonitor {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<Option<ResourceSummary>>>,
}

impl ResourceMonitor {
    fn start(interval: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let baseline = sample_resources();
        let started = Instant::now();
        let handle = thread::spawn(move || {
            let baseline = baseline?;
            let mut peak_rss_bytes = baseline.rss_bytes;
            let mut samples = 0usize;
            while !flag.load(Ordering::Relaxed) {
                thread::sleep(interval);
                if let Some(snapshot) = sample_resources() {
                    peak_rss_bytes = peak_rss_bytes.max(snapshot.rss_bytes);
                    samples += 1;
                }
            }
            let last = sample_resources()?;
            let wall = started.elapsed().as_secs_f64();
            let cpu = last
                .cpu_time
                .saturating_sub(baseline.cpu_time)
                .as_secs_f64();
            Some(ResourceSummary {
                cpu_percent: if wall > 0.0 { cpu / wall * 100.0 } else { 0.0 },
                peak_rss_bytes,
                samples,
            })
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> Option<ResourceSummary> {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.take()?.join().ok()?
    }
}

fn sample_resources() -> Option<ResourceSnapshot> {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-o", "time=", "-p", pid.as_str()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let mut fields = text.split_whitespace();
    let rss_kib: u64 = fields.next()?.parse().ok()?;
    let cpu_time = Duration::try_from_secs_f64(parse_ps_time(fields.next()?)?).ok()?;
    Some(ResourceSnapshot {
        cpu_time,
        rss_bytes: rss_kib * 1024,
    })
}

/// Parses CPU time from `ps`, which prints `[days-]hh:mm:ss[.ss]`.
fn parse_ps_time(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (days, clock) = match raw.split_once('-') {
        Some((days, clock)) => (days.parse::<f64>().ok()?, clock),
        None => (0.0, raw),
    };
    let mut seconds = 0.0;
    for part in clock.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    if !seconds.is_finite() {
        return None;
    }
    Some(days * 86_400.0 + seconds)
}

fn command_output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .unwrap_or_else(|| "unavailable".to_owned())
}

fn cpu_model() -> String {
    let from_proc = fs::read_to_string("/proc/cpuinfo").ok().and_then(|text| {
        text.lines()
            .find(|line| line.starts_with("model name"))
            .and_then(|line| line.split_once(':'))
            .map(|(_, value)| value.trim().to_owned())
    });
    if let Some(model) = from_proc {
        return model;
    }
    let from_sysctl = command_output("sysctl", &["-n", "machdep.cpu.brand_string"]);
    if from_sysctl != "unavailable" {
        return from_sysctl;
    }
    command_output("uname", &["-m"])
}

fn total_memory_mib() -> Option<u64> {
    if let Ok(text) = fs::read_to_string("/proc/meminfo")
        && let Some(kib) = text
            .lines()
            .find(|line| line.starts_with("MemTotal:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u64>().ok())
    {
        return Some(kib / 1024);
    }
    command_output("sysctl", &["-n", "hw.memsize"])
        .parse::<u64>()
        .ok()
        .map(|bytes| bytes / (1024 * 1024))
}

/// Serves the ping endpoint until the parent kills the process; used to
/// measure cold start of a genuinely fresh process.
async fn run_cold_start_server() -> Result<(), Box<dyn std::error::Error>> {
    let (_running, address, server) = start_ping_server().await?;
    println!("READY {address}");
    std::io::stdout().flush()?;
    let _ = server.await;
    Ok(())
}

/// Measures one cold start: spawn the child, wait for its handshake, issue the
/// first request and return the wall time in milliseconds.
fn cold_start_once() -> std::io::Result<f64> {
    let exe = std::env::current_exe()?;
    let started = Instant::now();
    let mut child = Command::new(exe)
        .arg(COLD_START_FLAG)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let result = wait_for_cold_start(&mut child, started);
    child.kill().ok();
    child.wait().ok();
    result
}

fn wait_for_cold_start(child: &mut Child, started: Instant) -> std::io::Result<f64> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("cold-start child has no stdout"))?;
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let address: SocketAddr = line
        .trim()
        .strip_prefix("READY ")
        .ok_or_else(|| std::io::Error::other(format!("unexpected handshake: {line:?}")))?
        .parse()
        .map_err(|error| std::io::Error::other(format!("invalid address: {error}")))?;

    let mut stream = StdTcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    stream.write_all(
        format!("GET /ping HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes(),
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    if !response.contains("pong") {
        return Err(std::io::Error::other(
            "cold-start server did not answer /ping",
        ));
    }
    Ok(started.elapsed().as_secs_f64() * 1000.0)
}

async fn bench_cold_start() -> Result<StartupResult, Box<dyn std::error::Error>> {
    let mut samples = Vec::with_capacity(COLD_START_RUNS);
    for _ in 0..COLD_START_RUNS {
        samples.push(tokio::task::spawn_blocking(cold_start_once).await??);
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    Ok(StartupResult {
        name: "Cold start (spawn → first HTTP response)".to_owned(),
        runs: samples.len(),
        min_ms: samples[0],
        median_ms: samples[samples.len() / 2],
        max_ms: samples[samples.len() - 1],
    })
}

fn format_optional(value: Option<f64>, precision: usize) -> String {
    match value {
        Some(value) => format!("{value:.precision$}"),
        None => "n/a".to_owned(),
    }
}

fn write_report(
    results: &[BenchmarkResult],
    sustained: &SustainedResult,
    startup: &StartupResult,
) -> std::io::Result<()> {
    let report_dir = Path::new("docs/benchmarks");
    fs::create_dir_all(report_dir)?;
    let report_path = report_dir.join("results.md");

    let memory = total_memory_mib()
        .map(|mib| format!(", {mib} MiB RAM"))
        .unwrap_or_default();
    let logical_cpus = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(0);

    let mut markdown = String::from("# AXVORA Benchmark Results\n\n## Environment\n\n");
    markdown.push_str(&format!(
        "- Date (UTC): {}\n",
        command_output("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"])
    ));
    markdown.push_str(&format!(
        "- Hardware: {} ({logical_cpus} logical CPUs{memory}), {} {}\n",
        cpu_model(),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    markdown.push_str(&format!(
        "- Kernel: {}\n",
        command_output("uname", &["-srm"])
    ));
    markdown.push_str(&format!(
        "- Toolchain: {}, {}\n",
        command_output("rustc", &["-vV"])
            .lines()
            .next()
            .unwrap_or("rustc unavailable"),
        command_output("cargo", &["--version"])
    ));
    markdown.push_str(&format!(
        "- Harness: axvora-benchmarks {}\n\n",
        env!("CARGO_PKG_VERSION")
    ));
    markdown.push_str(&format!(
        "## Method\n\n\
         - Smoke benchmark: one operation at a time, {smoke_warmup} discarded warmup iterations \
         (HTTP {http_warmup} after a {settle} ms server settle; ML-DSA {crypto_warmup}), \
         then fixed iteration counts (HTTP/ML-DSA {http_iters}, others 100-500), latency from \
         `std::time::Instant`, percentiles (nearest-rank) over the raw samples. HTTP keeps \
         one connection per request (`Connection: close`); ML-DSA uses a fixed 64-byte payload \
         buffer to remove allocator noise from the measured path.\n\
         - Sustained profile: HTTP GET /ping over loopback TCP, one connection per request, \
         bounded concurrency {concurrency}, {warmup} ms warmup (discarded), then a fixed \
         {duration} ms measurement window. Throughput = completed requests / measured wall \
         time. CPU (process-wide, 100% = one core) and peak RSS are sampled every \
         {interval} ms from `ps -o rss= -o time=` while the load runs.\n\
         - Cold start: wall time from spawning a fresh `axvora-benchmarks {flag}` process to \
         the first complete HTTP response, {runs} runs.\n\n",
        smoke_warmup = SMOKE_WARMUP,
        http_warmup = HTTP_SMOKE_WARMUP,
        settle = HTTP_SERVER_SETTLE.as_millis(),
        crypto_warmup = CRYPTO_SMOKE_WARMUP,
        http_iters = HTTP_SMOKE_ITERATIONS,
        concurrency = SUSTAINED_CONCURRENCY,
        warmup = SUSTAINED_WARMUP.as_millis(),
        duration = SUSTAINED_DURATION.as_millis(),
        interval = RESOURCE_SAMPLE_INTERVAL.as_millis(),
        flag = COLD_START_FLAG,
        runs = COLD_START_RUNS,
    ));

    markdown.push_str(
        "## Smoke benchmark\n\n| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |\n|---|---|---|---|---|---|---|\n",
    );
    for r in results {
        markdown.push_str(&format!(
            "| {} | {} | {:.2} | {:.1} | {:.3} | {:.3} | {:.3} |\n",
            r.name,
            r.iterations,
            r.duration_ms,
            r.throughput_ops_per_sec,
            r.p50_us,
            r.p95_us,
            r.p99_us
        ));
    }

    markdown.push_str(
        "\n## Sustained load profile\n\n| Operation | Concurrency | Warmup (ms) | Duration (ms) | Iterations | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) | CPU (%) | Peak RSS (MiB) | Resource samples |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let resource_samples = match sustained.resource_samples {
        Some(samples) => samples.to_string(),
        None => "n/a".to_owned(),
    };
    markdown.push_str(&format!(
        "| {} | {} | {:.0} | {:.0} | {} | {:.1} | {:.3} | {:.3} | {:.3} | {} | {} | {} |\n",
        sustained.name,
        sustained.concurrency,
        sustained.warmup_ms,
        sustained.duration_ms,
        sustained.iterations,
        sustained.throughput_ops_per_sec,
        sustained.p50_us,
        sustained.p95_us,
        sustained.p99_us,
        format_optional(sustained.cpu_percent, 0),
        format_optional(sustained.peak_rss_mib, 1),
        resource_samples,
    ));

    markdown.push_str(
        "\n## Cold start\n\n| Operation | Runs | Min (ms) | Median (ms) | Max (ms) |\n|---|---|---|---|---|\n",
    );
    markdown.push_str(&format!(
        "| {} | {} | {:.2} | {:.2} | {:.2} |\n",
        startup.name, startup.runs, startup.min_ms, startup.median_ms, startup.max_ms
    ));

    fs::write(&report_path, markdown)?;
    println!("\nBenchmark results written to {}", report_path.display());
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some(COLD_START_FLAG) {
        return run_cold_start_server().await;
    }

    println!("Running AXVORA Performance Benchmarks...");
    let mut results = Vec::new();

    let http_res = bench_http().await?;
    println!("  PASS: {}", http_res.name);
    results.push(http_res);

    let db_res = bench_db_sqlite().await?;
    println!("  PASS: {}", db_res.name);
    results.push(db_res);

    let msg_res = bench_messaging().await?;
    println!("  PASS: {}", msg_res.name);
    results.push(msg_res);

    let job_res = bench_jobs().await?;
    println!("  PASS: {}", job_res.name);
    results.push(job_res);

    let crypto_res = bench_crypto_ml_dsa()?;
    println!("  PASS: {}", crypto_res.name);
    results.push(crypto_res);

    let res_res = bench_resilience_rate_limiter()?;
    println!("  PASS: {}", res_res.name);
    results.push(res_res);

    let sustained = bench_http_sustained().await?;
    println!(
        "  PASS: {} ({} iterations, {:.0} ops/sec)",
        sustained.name, sustained.iterations, sustained.throughput_ops_per_sec
    );

    let startup = bench_cold_start().await?;
    println!(
        "  PASS: {} (median {:.2} ms over {} runs)",
        startup.name, startup.median_ms, startup.runs
    );

    write_report(&results, &sustained, &startup)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{calculate_percentiles, parse_ps_time};

    #[test]
    fn percentiles_preserve_sub_microsecond_latency() {
        assert_eq!(
            calculate_percentiles(vec![Duration::from_nanos(500)]),
            (0.5, 0.5, 0.5)
        );
    }

    #[test]
    fn percentiles_of_empty_samples_are_zero() {
        assert_eq!(calculate_percentiles(Vec::new()), (0.0, 0.0, 0.0));
    }

    #[test]
    fn parses_ps_cpu_time_formats() {
        assert_eq!(parse_ps_time("0:01.23"), Some(1.23));
        assert_eq!(parse_ps_time("01:02:03"), Some(3723.0));
        assert_eq!(
            parse_ps_time("1-02:03:04"),
            Some(86_400.0 + 2.0 * 3600.0 + 3.0 * 60.0 + 4.0)
        );
    }

    #[test]
    fn rejects_unparsable_ps_cpu_time() {
        assert_eq!(parse_ps_time(""), None);
        assert_eq!(parse_ps_time("bogus"), None);
    }
}
