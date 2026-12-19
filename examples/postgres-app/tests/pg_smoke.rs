//! Live-PostgreSQL smoke test. Requires AXVORA_TEST_DATABASE_URL pointing
//! at a disposable PostgreSQL database (the binary also reads DATABASE_URL;
//! the test passes the test URL through). Skipped with a clear message when
//! unset — never reported as a pass of the live path.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn request(addr: &str, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let body = body.unwrap_or("");
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).expect("write");
    let mut resp = String::new();
    stream.read_to_string(&mut resp).expect("read");
    let status: u16 = resp
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("status line");
    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn postgres_starter_end_to_end() {
    let Ok(db_url) = std::env::var("AXVORA_TEST_DATABASE_URL") else {
        eprintln!("SKIP live PG test: AXVORA_TEST_DATABASE_URL not set");
        return;
    };
    let port = 3100u16 + (std::process::id() % 400) as u16;
    let addr = format!("127.0.0.1:{port}");
    let child = Command::new(env!("CARGO_BIN_EXE_example-postgres-app"))
        .env("DATABASE_URL", &db_url)
        .env("AXVORA_DATABASE_TLS_MODE", "disabled")
        .env("AXVORA_LISTEN_ADDR", &addr)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn starter");
    let _guard = Guard(child);

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match TcpStream::connect(&addr) {
            Ok(_) => break,
            Err(e) => {
                assert!(Instant::now() < deadline, "starter did not start: {e}");
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }

    let (s, b) = request(&addr, "GET", "/health/live", None);
    assert_eq!(s, 200, "health/live: {b}");
    let (s, b) = request(&addr, "GET", "/ready/db", None);
    assert_eq!(s, 200, "ready/db: {b}");

    let (s, b) = request(&addr, "POST", "/items", Some(r#"{"name":"first"}"#));
    assert_eq!(s, 201, "create: {b}");
    assert!(b.contains("first"), "created body: {b}");

    let (s, b) = request(&addr, "POST", "/items", Some(r#"{"name":""}"#));
    assert_eq!(s, 422, "validation must reject empty name: {b}");

    let (s, b) = request(&addr, "GET", "/items?limit=10", None);
    assert_eq!(s, 200, "list: {b}");
    assert!(b.contains("first"), "listed items must contain created row: {b}");
}
