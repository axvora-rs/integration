use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::aggregate::{aggregate, derive_budgets};
use super::measure::{MeasurementError, wait_for_http};
use crate::exit_code::ToolResult;

use std::collections::BTreeMap;

pub fn run() -> ToolResult {
    let mut failures = 0;
    let mut check = |name: &str, condition: bool| {
        let status = if condition { "PASS" } else { "FAIL" };
        println!("  {status}: {name}");
        if !condition {
            failures += 1;
        }
    };

    println!("DX measurement self-test");
    let stats = aggregate(&[0.040, 0.050, 0.045]).expect("aggregate");
    check(
        "median of three",
        stats.get("median").and_then(Value::as_f64) == Some(0.045),
    );
    check(
        "min of three",
        stats.get("min").and_then(Value::as_f64) == Some(0.040),
    );
    check(
        "max of three",
        stats.get("max").and_then(Value::as_f64) == Some(0.050),
    );
    let even = aggregate(&[10.0, 20.0]).expect("aggregate");
    check(
        "median of two is the mean",
        even.get("median").and_then(Value::as_f64) == Some(15.0),
    );

    let mut targets = BTreeMap::new();
    targets.insert("time_to_first_app_seconds".into(), 300u64);
    targets.insert("time_to_first_deployment_seconds".into(), 900u64);
    let aggregates = serde_json::json!({
        "dx/test/op": aggregate(&[100.0, 120.0, 110.0]).unwrap()
    });
    let budgets = derive_budgets(&aggregates, "test-hardware", &targets, None);
    let entry = &budgets["budgets"][0];
    check(
        "baseline is the best value",
        entry.get("baseline").and_then(Value::as_f64) == Some(100.0),
    );
    check(
        "tolerance covers the worst value",
        entry.get("tolerance").and_then(Value::as_f64) == Some(0.2),
    );
    let zero = derive_budgets(
        &serde_json::json!({
            "dx/test/zero": aggregate(&[5.0, 5.0]).unwrap()
        }),
        "test-hardware",
        &targets,
        None,
    );
    check(
        "zero spread is excluded",
        zero["budgets"]
            .as_array()
            .map(|a| a.is_empty())
            .unwrap_or(false)
            && zero["excluded"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false),
    );

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(e) => return ToolResult::Fail(format!("bind: {e}")),
    };
    let addr = listener.local_addr().expect("addr");
    let status_flag = std::sync::Arc::new(std::sync::atomic::AtomicU16::new(200));
    let flag = status_flag.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let code = flag.load(std::sync::atomic::Ordering::Relaxed);
            let mut stream = stream;
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let body = b"ok";
            let response = format!(
                "HTTP/1.1 {code} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    // Give the server a moment.
    thread::sleep(Duration::from_millis(50));
    let url = format!("http://127.0.0.1:{}/", addr.port());
    let accept_ok = match wait_for_http(&url, 5.0, None) {
        Ok((elapsed, status, body)) => status == 200 && body == "ok" && elapsed >= 0.0,
        Err(e) => {
            println!("  note: readiness poller error: {e}");
            false
        }
    };
    check("readiness poller accepts 200", accept_ok);
    status_flag.store(503, std::sync::atomic::Ordering::Relaxed);
    let rejected = matches!(wait_for_http(&url, 0.4, None), Err(MeasurementError(_)));
    check("readiness poller rejects 503", rejected);

    println!(
        "\nSelf-test {}: {failures} failure(s)",
        if failures == 0 { "passed" } else { "FAILED" }
    );
    if failures == 0 {
        ToolResult::Ok(String::new())
    } else {
        ToolResult::Fail(String::new())
    }
}
