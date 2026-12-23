use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::Client;
use sentry::TracesSamplingStrategy;
use sentry::protocol::Envelope;

use super::{Limits, Reporter, Settings};
use crate::reporting::event::{Kind, Report, STACK_SOURCE, StackSource};
use crate::reporting::settings::{Environment, TEST_DSN};
use crate::reporting::stack::Stack;
use crate::reporting::worker::Control;

#[test]
fn sliding_limits_reserve_space_for_severe_errors() {
    let mut limits = Limits::default();
    let now = Instant::now();
    let route =
        crate::http::Route::from_request(&axum::extract::Request::new(axum::body::Body::empty()));
    let ordinary = |n| Kind::Http(route, StatusCode::from_u16(n).unwrap());
    for _ in 0..5 {
        assert!(limits.admit(ordinary(500), now));
    }
    assert!(!limits.admit(ordinary(500), now));
    for code in 501..548 {
        assert!(limits.admit(ordinary(code), now));
    }
    assert!(!limits.admit(ordinary(548), now));
    let severe = Kind::Panic;
    for _ in 0..8 {
        assert!(limits.admit(severe, now));
    }
    assert!(!limits.admit(severe, now));
    assert!(limits.admit(ordinary(500), now + Duration::from_secs(60)));
}

#[test]
fn respects_receiver_backoff() {
    for (status, key, value) in [
        (200, "x-sentry-rate-limits", "30:error:project"),
        (429, "retry-after", "60"),
        (429, "x-unrelated", ""),
    ] {
        let mut limits = Limits::default();
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(key, value.parse().unwrap());
        limits.update(StatusCode::from_u16(status).unwrap(), &headers);
        assert!(!limits.admit(Kind::Panic, Instant::now()));
    }
}

#[test]
fn loopback_receives_only_the_approved_error() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let endpoint = format!("http://{}/api/42/envelope/", listener.local_addr().unwrap());
    let settings = Settings::parse(TEST_DSN, Some(Environment::Staging.into_str()), None)
        .unwrap()
        .unwrap();
    let reporter = Reporter::connect(
        settings,
        Arc::new(Control::default()),
        Client::builder().no_proxy().build().unwrap(),
        endpoint.parse().unwrap(),
    )
    .unwrap();
    assert!(matches!(
        reporter.client.options().traces_sampling_strategy,
        TracesSamplingStrategy::Disabled
    ));
    assert!(!reporter.client.options().send_default_pii);
    let report = Report::new(Kind::Panic, Stack::capture());
    let expected = report.event(reporter.environment);
    *reporter.transport.approved.lock().unwrap() = Some((report.kind, expected.clone()));
    let mut tainted = expected.clone();
    tainted.message = Some("private-marker".into());
    assert!(reporter.transport.before_send(tainted.clone()).is_none());
    assert!(reporter.transport.encode(Envelope::from(tainted)).is_none());
    let peer = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let mut socket = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let mut length = None;
        let mut auth = false;
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("POST /api/42/envelope/ "));
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let header = line.to_ascii_lowercase();
            if header.starts_with("x-sentry-auth:") {
                auth = header.contains("sentry_key=public");
            }
            if let Some(n) = header.strip_prefix("content-length:") {
                length = Some(n.trim().parse::<usize>().unwrap());
            }
        }
        assert!(auth);
        let mut body = vec![0; length.unwrap()];
        reader.read_exact(&mut body).unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
        body
    });
    reporter.capture(report);
    reporter.finish();
    let body = peer.join().unwrap();
    let text = std::str::from_utf8(&body).unwrap();
    assert_eq!(text.lines().count(), 3);
    for forbidden in [
        "private-marker",
        "example.invalid",
        "public",
        "\"trace\"",
        "sdk",
        "user",
        "server_name",
        "client_report",
        "request",
        "contexts",
        "transaction",
        "breadcrumbs",
    ] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
    let envelope = Envelope::from_slice(&body).unwrap();
    assert_eq!(envelope.items().count(), 1);
    let event = envelope.event().unwrap();
    assert_eq!(event.fingerprint, expected.fingerprint);
    assert_eq!(event.tags[STACK_SOURCE], StackSource::Origin.into_str());
    assert!(event.contexts.is_empty() && event.user.is_none() && event.request.is_none());
    let [sentry::protocol::DebugImage::Symbolic(image)] = event.debug_meta.images.as_slice() else {
        panic!("expected one native executable");
    };
    assert!(!image.id.is_nil());
    assert!(!image.name.contains(['/', '\\']));
    assert!(
        image
            .debug_file
            .as_deref()
            .is_none_or(|name| !name.contains(['/', '\\']))
    );
    let frames = &event.exception.values[0]
        .stacktrace
        .as_ref()
        .unwrap()
        .frames;
    assert!(!frames.is_empty());
    for frame in frames {
        let ip = frame.instruction_addr.unwrap().0;
        assert!((image.image_addr.0..image.image_addr.0 + image.image_size).contains(&ip));
        assert!(frame.filename.is_none() && frame.abs_path.is_none() && frame.function.is_none());
    }
    assert_eq!(event.environment.as_deref(), Some("staging"));
}
