//! Optional Prometheus metrics for one gameplay worker (docs/metrics.md). Recording only adds to
//! atomics, so it can never delay the world step; text is built when a scraper asks.
use std::{
    fmt::Write as _,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// `IP:port` to serve `GET /metrics` on; unset is off. A variable rather than a flag, because a
/// worker image that predates it ignores it, where an unknown flag stops the worker.
pub const LISTEN_VARIABLE: &str = "MAG_METRICS_LISTEN";
/// The world scheduler's interval, which a step must fit in.
pub const STEP_INTERVAL: Duration = Duration::from_millis(50);

const REQUEST_DEADLINE: Duration = Duration::from_secs(2);
const MAXIMUM_HEAD_BYTES: usize = 4096;
/// Upper bucket bounds in microseconds, with one at the 50 ms step interval.
const BOUNDS_US: [u64; 13] = [
    1_000, 2_500, 5_000, 10_000, 20_000, 30_000, 40_000, 50_000, 75_000, 100_000, 250_000, 500_000,
    1_000_000,
];

#[derive(Default)]
struct Histogram {
    buckets: [AtomicU64; BOUNDS_US.len()],
    overflow: AtomicU64,
    sum_us: AtomicU64,
}

impl Histogram {
    fn observe(&self, us: u64) {
        BOUNDS_US
            .iter()
            .position(|bound| us <= *bound)
            .map_or(&self.overflow, |index| &self.buckets[index])
            .fetch_add(1, Relaxed);
        self.sum_us.fetch_add(us, Relaxed);
    }

    fn render(&self, out: &mut String, name: &str, help: &str) {
        let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} histogram");
        let mut total = 0;
        for (bound, bucket) in BOUNDS_US.iter().zip(&self.buckets) {
            total += bucket.load(Relaxed);
            let _ = writeln!(out, "{name}_bucket{{le=\"{}\"}} {total}", seconds(*bound));
        }
        // The count is the sum of the buckets read above, so one scrape is always consistent.
        total += self.overflow.load(Relaxed);
        let _ = writeln!(
            out,
            "{name}_bucket{{le=\"+Inf\"}} {total}\n{name}_sum {}\n{name}_count {total}",
            seconds(self.sum_us.load(Relaxed))
        );
    }
}

fn seconds(us: u64) -> f64 {
    us as f64 / 1_000_000.0
}

/// What one worker counts: durations and totals only, never a player, reservation or match.
#[derive(Default)]
pub struct WorldMetrics {
    steps: Histogram,
    lock_wait_us: AtomicU64,
    step_failures: AtomicU64,
    skipped_steps: AtomicU64,
    events: Histogram,
}

impl WorldMetrics {
    /// One scheduled world step: its wait for the world lock and its work under it.
    pub fn record_step(&self, lock_wait_us: u64, engine_us: u64, ok: bool) {
        self.steps.observe(lock_wait_us.saturating_add(engine_us));
        self.lock_wait_us.fetch_add(lock_wait_us, Relaxed);
        if !ok {
            self.step_failures.fetch_add(1, Relaxed);
        }
    }

    /// Steps the scheduler dropped because earlier ones ran past their time.
    pub fn record_skipped(&self, steps: u64) {
        self.skipped_steps.fetch_add(steps, Relaxed);
    }

    /// One client event from Horizon: lock wait and work together.
    pub fn record_event(&self, us: u64) {
        self.events.observe(us);
    }

    /// Prometheus text format 0.0.4.
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(4096);
        self.steps.render(
            &mut out,
            "mag_world_step_seconds",
            "Time one world step took, waiting for the world lock included.",
        );
        self.events.render(
            &mut out,
            "mag_bridge_event_seconds",
            "Time one client event took, waiting for the world lock included.",
        );
        for (name, help, value) in [
            (
                "mag_world_step_lock_wait_seconds_total",
                "Time world steps spent waiting for the world lock.",
                seconds(self.lock_wait_us.load(Relaxed)),
            ),
            (
                "mag_world_step_failures_total",
                "World steps that ended in an error.",
                self.step_failures.load(Relaxed) as f64,
            ),
            (
                "mag_world_steps_skipped_total",
                "World steps dropped because an earlier step ran late.",
                self.skipped_steps.load(Relaxed) as f64,
            ),
        ] {
            let _ = writeln!(
                out,
                "# HELP {name} {help}\n# TYPE {name} counter\n{name} {value}"
            );
        }
        let _ = writeln!(
            out,
            "# HELP mag_world_step_interval_seconds Time between scheduled world steps.\n\
             # TYPE mag_world_step_interval_seconds gauge\n\
             mag_world_step_interval_seconds {}\n\
             # HELP mag_gameplay_build_info The gameplay version, as a label.\n\
             # TYPE mag_gameplay_build_info gauge\n\
             mag_gameplay_build_info{{version=\"{}\"}} 1",
            STEP_INTERVAL.as_secs_f64(),
            env!("CARGO_PKG_VERSION")
        );
        out
    }
}

/// Scheduled steps missed when the step due before `next_due` only starts at `now`.
pub fn skipped_steps(next_due: Instant, now: Instant, interval: Duration) -> u64 {
    (now.saturating_duration_since(next_due).as_micros() / interval.as_micros().max(1)) as u64
}

/// Parse [`LISTEN_VARIABLE`]; unset or blank is off.
pub fn listen_address(value: Option<String>) -> io::Result<Option<SocketAddr>> {
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };
    match value.trim().parse::<SocketAddr>() {
        Ok(address) if address.port() != 0 => Ok(Some(address)),
        _ => Err(io::Error::other(format!(
            "{LISTEN_VARIABLE} must be an IP address and port, for example 0.0.0.0:9464"
        ))),
    }
}

/// Answer scrapes on their own thread, one at a time. Each request has a deadline, so a silent
/// client only delays the next scrape.
pub fn serve(listener: TcpListener, metrics: Arc<WorldMetrics>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("metrics".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    // A scraper that hangs up is its own problem, not the worker's.
                    Ok(stream) => drop(answer(stream, &metrics)),
                    // Out of descriptors, for example: do not spin on it.
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })
        .map(drop)
}

fn answer(mut stream: TcpStream, metrics: &WorldMetrics) -> io::Result<()> {
    let deadline = Instant::now() + REQUEST_DEADLINE;
    stream.set_write_timeout(Some(REQUEST_DEADLINE))?;
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || head.len() >= MAXIMUM_HEAD_BYTES {
            return Ok(());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut chunk)? {
            0 => return Ok(()),
            read => head.extend_from_slice(&chunk[..read]),
        }
    }
    let line = head.split(|byte| *byte == b'\r').next().unwrap_or_default();
    let mut words = line.split(|byte| *byte == b' ');
    let (method, target, version) = (words.next(), words.next(), words.next());
    let path = target.and_then(|target| target.split(|byte| *byte == b'?').next());
    let (status, body) = match (method, path, version) {
        (_, _, None) => ("400 Bad Request", String::new()),
        (Some(b"GET"), Some(b"/metrics"), _) => ("200 OK", metrics.render()),
        (_, Some(b"/metrics"), _) => ("405 Method Not Allowed", String::new()),
        _ => ("404 Not Found", String::new()),
    };
    let allow = if status.starts_with("405") {
        "Allow: GET\r\n"
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\n\
         Content-Length: {}\r\n{allow}Connection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}
