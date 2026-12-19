//! Reproducible benchmark suite for AXVORA.
//!
//! Measures HTTP, database, messaging, jobs, transfer, crypto, and resilience
//! operations and writes structured results with p50/p95/p99 latency.

use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use axvora::{
    Axvora, HttpService, Service, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};
use axvora_crypto::{SignatureAlgorithm, SignatureProvider, ml_dsa::MlDsaSignatureProvider};
use axvora_db::{DatabaseConfig, DatabaseId, DatabaseProvider, sqlite::SqliteProvider};
use axvora_jobs::{Job, JobQueue, sql::sqlite::Store as JobStore};
use axvora_messaging::{Outbox, OutboxMessage, sql::sqlite::Store as MsgStore};
use axvora_resilience::{KeyedRateLimiter, RateLimitConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

async fn bench_http() -> Result<BenchmarkResult, Box<dyn std::error::Error>> {
    let app = Axvora::builder()
        .application_name("bench-http")
        .register_http(BenchmarkService)
        .build()?;
    #[cfg(axvora_local_source)]
    let mut app = app;
    let running = app.start().await?;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let router = running.router();
    let server = tokio::spawn(async move {
        let _ = axvora::axum::serve(listener, router).await;
    });

    let iterations = 100;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for _ in 0..iterations {
        let start = Instant::now();
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let request = format!("GET /ping HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        latencies.push(start.elapsed());
    }

    let elapsed = start_total.elapsed();
    server.abort();
    #[cfg(axvora_local_source)]
    let mut running = running;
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
    let iterations = 100;
    let mut latencies = Vec::with_capacity(iterations);
    let start_total = Instant::now();

    for i in 0..iterations {
        let start = Instant::now();
        let message = format!("payload-for-signing-{i}");
        let signature = provider.sign(message.as_bytes())?;
        provider.verify(message.as_bytes(), &signature)?;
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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

    // Write markdown report
    let report_dir = Path::new("docs/benchmarks");
    fs::create_dir_all(report_dir)?;
    let report_path = report_dir.join("results.md");

    let mut markdown = String::from(
        "# AXVORA Benchmark Results\n\n| Operation | Iterations | Duration (ms) | Throughput (ops/sec) | p50 (µs) | p95 (µs) | p99 (µs) |\n|---|---|---|---|---|---|---|\n",
    );
    for r in &results {
        markdown.push_str(&format!(
            "| {} | {} | {:.2} | {:.1} | {:.1} | {:.1} | {:.1} |\n",
            r.name,
            r.iterations,
            r.duration_ms,
            r.throughput_ops_per_sec,
            r.p50_us,
            r.p95_us,
            r.p99_us
        ));
    }
    fs::write(&report_path, markdown)?;
    println!("\nBenchmark results written to {}", report_path.display());

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::calculate_percentiles;

    #[test]
    fn percentiles_preserve_sub_microsecond_latency() {
        assert_eq!(
            calculate_percentiles(vec![Duration::from_nanos(500)]),
            (0.5, 0.5, 0.5)
        );
    }
}
