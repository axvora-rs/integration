//! Statistical benchmarks for representative local AXVORA operations.

#![allow(clippy::expect_used)]

use std::hint::black_box;

use axvora_crypto::{SignatureAlgorithm, SignatureProvider, ml_dsa::MlDsaSignatureProvider};
use axvora_resilience::{KeyedRateLimiter, RateLimitConfig};
use criterion::{Criterion, criterion_group, criterion_main};
use sqlx::sqlite::SqlitePoolOptions;
use tokio::runtime::Builder;

fn benchmark_rate_limiter(criterion: &mut Criterion) {
    let limiter = KeyedRateLimiter::new(RateLimitConfig {
        capacity: u32::MAX,
        refill_per_second: 1.0,
        max_keys: 1,
    })
    .expect("valid benchmark limiter configuration");

    criterion.bench_function("resilience/rate_limiter_check", |bencher| {
        bencher.iter(|| {
            black_box(
                limiter
                    .check(black_box("tenant"))
                    .expect("rate limit check succeeds"),
            )
        });
    });
}

fn benchmark_ml_dsa(criterion: &mut Criterion) {
    let provider = MlDsaSignatureProvider::generate(SignatureAlgorithm::MlDsa44)
        .expect("generate benchmark key");
    let message = b"AXVORA Criterion benchmark payload";

    criterion.bench_function("crypto/ml_dsa_44_sign_verify", |bencher| {
        bencher.iter(|| {
            let signature = provider
                .sign(black_box(message))
                .expect("ML-DSA signing succeeds");
            provider
                .verify(black_box(message), black_box(&signature))
                .expect("ML-DSA verification succeeds");
            black_box(signature)
        });
    });
}

fn benchmark_sqlite_insert(criterion: &mut Criterion) {
    let runtime = Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build benchmark runtime");
    let pool = runtime
        .block_on(async {
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await?;
            sqlx::query("CREATE TABLE bench_items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
                .execute(&pool)
                .await?;
            Ok::<_, sqlx::Error>(pool)
        })
        .expect("initialize in-memory benchmark database");

    criterion.bench_function("database/sqlite_memory_upsert", |bencher| {
        bencher.to_async(&runtime).iter(|| async {
            sqlx::query("INSERT OR REPLACE INTO bench_items (id, name) VALUES (1, ?)")
                .bind(black_box("criterion"))
                .execute(&pool)
                .await
                .expect("SQLite insert succeeds")
        });
    });
}

fn benchmarks(criterion: &mut Criterion) {
    benchmark_rate_limiter(criterion);
    benchmark_ml_dsa(criterion);
    benchmark_sqlite_insert(criterion);
}

criterion_group!(benches, benchmarks);
criterion_main!(benches);
