// SYNTHETIC: every value in this suite is authored in code; no game catalogs or captures.
use mag_gameplay::metrics::{self, WorldMetrics};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

fn value(text: &str, series: &str) -> f64 {
    text.lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("missing {series} in\n{text}"))
        .parse()
        .unwrap()
}

#[test]
fn steps_fill_cumulative_buckets_including_the_lock_wait() {
    let metrics = WorldMetrics::default();
    metrics.record_step(0, 4_000, true);
    // Exactly the 50 ms interval is on time; the lock wait counts toward the step.
    metrics.record_step(10_000, 40_000, true);
    metrics.record_step(10_001, 40_000, false);
    metrics.record_step(0, 9_000_000, true);
    metrics.record_skipped(3);
    let text = metrics.render();
    let bucket = |le: &str| {
        value(
            &text,
            &format!("mag_world_step_seconds_bucket{{le=\"{le}\"}}"),
        )
    };
    assert_eq!(bucket("0.0025"), 0.0);
    assert_eq!(bucket("0.005"), 1.0);
    assert_eq!(bucket("0.05"), 2.0);
    assert_eq!(bucket("0.075"), 3.0);
    assert_eq!(bucket("1"), 3.0);
    assert_eq!(bucket("+Inf"), 4.0);
    assert_eq!(value(&text, "mag_world_step_seconds_count"), 4.0);
    assert!((value(&text, "mag_world_step_seconds_sum") - 9.104_001).abs() < 1e-9);
    assert!((value(&text, "mag_world_step_lock_wait_seconds_total") - 0.020_001).abs() < 1e-9);
    assert_eq!(value(&text, "mag_world_step_failures_total"), 1.0);
    assert_eq!(value(&text, "mag_world_steps_skipped_total"), 3.0);
    assert_eq!(value(&text, "mag_world_step_interval_seconds"), 0.05);
}

#[test]
fn client_events_are_timed_apart_from_steps() {
    let metrics = WorldMetrics::default();
    metrics.record_event(1_500);
    let text = metrics.render();
    assert_eq!(value(&text, "mag_bridge_event_seconds_count"), 1.0);
    assert_eq!(value(&text, "mag_world_step_seconds_count"), 0.0);
}

#[test]
fn every_series_has_one_help_and_type_line() {
    let text = WorldMetrics::default().render();
    let types: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("# TYPE "))
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    for name in &types {
        assert_eq!(text.matches(&format!("# HELP {name} ")).count(), 1);
        assert_eq!(types.iter().filter(|other| *other == name).count(), 1);
    }
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        assert!(types.iter().any(|name| line.starts_with(name)), "{line}");
    }
    assert!(text.ends_with('\n'));
}

#[test]
fn missed_intervals_are_all_counted() {
    let interval = Duration::from_millis(50);
    let due = Instant::now();
    let after = |ms| due + Duration::from_millis(ms);
    assert_eq!(metrics::skipped_steps(due, due, interval), 0);
    assert_eq!(metrics::skipped_steps(due, after(49), interval), 0);
    assert_eq!(metrics::skipped_steps(due, after(50), interval), 1);
    assert_eq!(metrics::skipped_steps(due, after(175), interval), 3);
    assert_eq!(metrics::skipped_steps(after(50), due, interval), 0);
}

#[test]
fn the_listen_address_is_optional_and_strict() {
    assert_eq!(metrics::listen_address(None).unwrap(), None);
    assert_eq!(metrics::listen_address(Some(" ".into())).unwrap(), None);
    assert_eq!(
        metrics::listen_address(Some("0.0.0.0:9464".into())).unwrap(),
        Some(SocketAddr::from(([0, 0, 0, 0], 9464)))
    );
    for invalid in ["9464", "0.0.0.0", "localhost:9464", "0.0.0.0:0"] {
        let error = metrics::listen_address(Some(invalid.into())).unwrap_err();
        assert!(error.to_string().contains("MAG_METRICS_LISTEN"), "{error}");
    }
}

fn start() -> (SocketAddr, Arc<WorldMetrics>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let metrics = Arc::new(WorldMetrics::default());
    metrics::serve(listener, Arc::clone(&metrics)).unwrap();
    (address, metrics)
}

fn exchange(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn the_endpoint_serves_only_get_metrics() {
    let (address, metrics) = start();
    metrics.record_step(0, 1_000, true);
    let reply = exchange(
        address,
        "GET /metrics?x=1 HTTP/1.1\r\nHost: synthetic\r\n\r\n",
    );
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
    assert!(head.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8"));
    assert!(head.contains(&format!("Content-Length: {}", body.len())));
    assert_eq!(value(body, "mag_world_step_seconds_count"), 1.0);
    assert!(exchange(address, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404 "));
    assert!(exchange(address, "POST /metrics HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405 "));
    assert!(exchange(address, "nonsense\r\n\r\n").starts_with("HTTP/1.1 400 "));
}

#[test]
fn a_silent_client_does_not_stop_later_scrapes() {
    let (address, _metrics) = start();
    let _silent = TcpStream::connect(address).unwrap();
    assert!(exchange(address, "GET /metrics HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200 "));
}
