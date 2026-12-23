//! Notification transport contracts.
//!
//! `MemoryTransport` is checked locally. `MailgunTransport` is checked against
//! a loopback HTTP mock (the transport explicitly opts into plain HTTP only for
//! loopback). SMTP is covered by the repository's live SMTP sink suite.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::Duration;

use axvora_contracts::memory_transport_contract;
use axvora_notifications::{
    Channel, Rendered, Transport,
    mailgun::{MailgunConfig, MailgunTransport},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn memory_transport_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    memory_transport_contract().await
}

/// Accepts exactly one request, answers with `status`, and returns the raw
/// request bytes it saw.
async fn spawn_mock(status: u16) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind loopback mock");
    let address = listener.local_addr().expect("mock address");
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept one request");
        let mut buffer = vec![0u8; 16 * 1024];
        let read = socket.read(&mut buffer).await.expect("read request");
        buffer.truncate(read);
        socket
            .write_all(
                format!("HTTP/1.1 {status} Mock\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .expect("write response");
        buffer
    });
    (format!("http://{address}"), handle)
}

fn config(base_url: String) -> MailgunConfig {
    MailgunConfig::new(
        "contracts.example.test",
        "contract-api-key",
        "sender@example.test",
    )
    .with_base_url(base_url)
    .with_timeout(Duration::from_secs(5))
    .with_insecure_loopback()
}

#[tokio::test]
async fn mailgun_transport_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    let (base_url, server) = spawn_mock(200).await;
    let transport = MailgunTransport::new(config(base_url))?;
    let rendered = Rendered {
        subject: Some("contract subject".to_owned()),
        body: "contract body".to_owned(),
    };
    transport
        .deliver(
            Channel::Email,
            "recipient@example.test",
            &rendered,
            Some("tenant-contract"),
        )
        .await?;

    let request = String::from_utf8_lossy(&server.await?).into_owned();
    assert!(
        request.starts_with("POST /v3/contracts.example.test/messages"),
        "unexpected request line: {:?}",
        request.lines().next()
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: basic"),
        "Mailgun must authenticate with HTTP Basic"
    );
    assert!(
        request.contains("tenant-contract"),
        "the tenant must be forwarded as a form field"
    );
    assert!(
        !request.contains("contract-api-key"),
        "the API key must never appear in cleartext"
    );
    Ok(())
}

#[tokio::test]
async fn mailgun_transport_reports_provider_failure() -> Result<(), Box<dyn std::error::Error>> {
    let (base_url, server) = spawn_mock(500).await;
    let transport = MailgunTransport::new(config(base_url))?;
    let rendered = Rendered {
        subject: None,
        body: "contract body".to_owned(),
    };
    let result = transport
        .deliver(Channel::Email, "recipient@example.test", &rendered, None)
        .await;
    let _ = server.await?;
    assert!(result.is_err(), "an HTTP 500 must be a delivery error");
    Ok(())
}

#[tokio::test]
async fn mailgun_transport_rejects_invalid_input_without_network()
-> Result<(), Box<dyn std::error::Error>> {
    let transport = MailgunTransport::new(config("http://127.0.0.1:9".to_owned()))?;
    let rendered = Rendered {
        subject: Some("ok\r\nBcc: attacker@example.test".to_owned()),
        body: "contract body".to_owned(),
    };
    assert!(
        transport
            .deliver(Channel::Email, "recipient@example.test", &rendered, None)
            .await
            .is_err(),
        "header injection must be rejected before any request"
    );
    assert!(
        transport
            .deliver(
                Channel::Sms,
                "+10000000000",
                &Rendered {
                    subject: None,
                    body: "contract body".to_owned()
                },
                None
            )
            .await
            .is_err(),
        "Mailgun only delivers email"
    );
    Ok(())
}

#[test]
fn mailgun_config_debug_redacts_the_api_key() {
    let config = MailgunConfig::new(
        "contracts.example.test",
        "super-secret",
        "sender@example.test",
    );
    let debug = format!("{config:?}");
    assert!(!debug.contains("super-secret"));
    assert!(debug.contains("[REDACTED]"));
}
