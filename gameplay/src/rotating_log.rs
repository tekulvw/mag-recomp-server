//! Segmented append-only log files, bounded by age and by total size.
//!
//! Callers write one complete record and then flush, as the evidence recorder
//! and tick telemetry already do. Bytes are buffered until that flush, so a
//! rotation always happens between records and no record is split across
//! segments. Rotation opens the next segment only when the current one already
//! holds data and the pending record would push it past the segment size, so a
//! record larger than the segment size occupies a segment of its own.
//!
//! The first segment is the configured path itself; later segments append a
//! six-digit index (`events.jsonl.000001`, ...). Every segment is created
//! exclusively, so existing files are never overwritten. A closed segment is
//! removed once the retention duration has elapsed since it was closed; the
//! active segment is never removed. Record sequence numbers continue across
//! segments, so a gap left by retention is visible.
//!
//! The logs of one process share a [`LogSet`], and with it one optional cap on
//! their total size, wherever each log is written. The cap is a last resort:
//! only when the next record would pass it, closed segments of any log in the
//! set are removed, oldest first, until the record fits, and each removal is
//! reported on stderr. Files left by earlier runs can be counted too
//! ([`LogSet::count_earlier_runs`]); they are the oldest, so they go first.
//!
//! A file that cannot be deleted never fails a log: the match matters more than
//! the cap. It is reported once, stays counted, and is tried again whenever a
//! log closes a segment; meanwhile the next oldest file goes instead.
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

/// Smallest accepted segment size; smaller values would rotate on almost every record.
pub const MINIMUM_SEGMENT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotationPolicy {
    pub segment_bytes: u64,
    pub retention: Option<Duration>,
    /// Cap on all segments together, the active ones included.
    pub max_total_bytes: Option<u64>,
}

impl RotationPolicy {
    pub fn validate(self) -> Result<Self, &'static str> {
        if self.segment_bytes < MINIMUM_SEGMENT_BYTES {
            return Err("log_segment_bytes_too_small");
        }
        if self.retention.is_some_and(|r| r.is_zero()) {
            return Err("log_retention_must_be_positive");
        }
        // Active segments are never removed, so the event log's and tick
        // telemetry's must fit together.
        if self
            .max_total_bytes
            .is_some_and(|max| max / 2 < self.segment_bytes)
        {
            return Err("log_max_total_bytes_below_two_segments");
        }
        Ok(self)
    }
}

struct Segment {
    path: PathBuf,
    bytes: u64,
    closed_at: SystemTime,
    /// Left by an earlier run: only the cap removes it.
    earlier: bool,
    /// Could not be deleted since a log last closed a segment.
    set_aside: bool,
    failure_reported: bool,
}

impl Segment {
    fn new(path: PathBuf, bytes: u64, closed_at: SystemTime, earlier: bool) -> Self {
        Self {
            path,
            bytes,
            closed_at,
            earlier,
            set_aside: false,
            failure_reported: false,
        }
    }
}

#[derive(Default)]
struct Ledger {
    /// Files that may be deleted, oldest first; those of earlier runs lead.
    closed: VecDeque<Segment>,
    /// Bytes in `closed` and in the active segments.
    total: u64,
}

/// Told what the set does to its files, one JSON line each.
type Reporter = Arc<dyn Fn(serde_json::Value) + Send + Sync>;

fn report_on_stderr(line: serde_json::Value) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl Ledger {
    /// Delete one file and return it, or set it aside when that fails.
    fn discard(&mut self, index: usize, report: &dyn Fn(serde_json::Value)) -> Option<Segment> {
        let file = &mut self.closed[index];
        if file.set_aside {
            return None;
        }
        if let Err(error) = remove(&file.path) {
            file.set_aside = true;
            if !file.failure_reported {
                file.failure_reported = true;
                report(
                    serde_json::json!({"event":"log_removal_failed","file":file.path.to_string_lossy(),"bytes":file.bytes,"error":error.to_string()}),
                );
            }
            return None;
        }
        if file.earlier {
            // Succeeds only for the run directory's last file.
            let _ = std::fs::remove_dir(file.path.parent().unwrap());
        }
        self.total -= file.bytes;
        self.closed.remove(index)
    }
    /// Delete the oldest files until `bytes` more fit below `max`, or none is left to delete.
    fn make_room(&mut self, bytes: u64, max: u64, report: &dyn Fn(serde_json::Value)) {
        let mut index = 0;
        while self.total.saturating_add(bytes) > max && index < self.closed.len() {
            match self.discard(index, report) {
                Some(file) => report(
                    serde_json::json!({"event":"log_removed_by_size_cap","file":file.path.to_string_lossy(),"bytes":file.bytes}),
                ),
                None => index += 1,
            }
        }
    }
    fn expire(&mut self, retention: Duration, now: SystemTime, report: &dyn Fn(serde_json::Value)) {
        let mut index = 0;
        while let Some(file) = self.closed.get(index) {
            let expired = now
                .duration_since(file.closed_at)
                .is_ok_and(|age| age >= retention);
            if !file.earlier && !expired {
                break;
            }
            if file.earlier || self.discard(index, report).is_none() {
                index += 1;
            }
        }
    }
}

/// The logs of one process, held to one rotation policy together.
#[derive(Clone)]
pub struct LogSet {
    policy: RotationPolicy,
    clock: fn() -> SystemTime,
    report: Reporter,
    ledger: Arc<Mutex<Ledger>>,
}

impl LogSet {
    pub fn new(policy: RotationPolicy) -> io::Result<Self> {
        Self::with_hooks(policy, SystemTime::now, Arc::new(report_on_stderr))
    }
    fn with_hooks(
        policy: RotationPolicy,
        clock: fn() -> SystemTime,
        report: Reporter,
    ) -> io::Result<Self> {
        Ok(Self {
            policy: policy.validate().map_err(io::Error::other)?,
            clock,
            report,
            ledger: Arc::default(),
        })
    }
    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn expire(&self, ledger: &mut Ledger) {
        if let Some(retention) = self.policy.retention {
            ledger.expire(retention, (self.clock)(), &*self.report);
        }
    }
    /// Count the files of earlier runs towards the size cap, oldest first.
    ///
    /// Each run has its own directory, named `prefix` plus a suffix. Only
    /// regular files directly inside such a directory are counted, and only
    /// those can ever be removed; symbolic links are not followed. Directories
    /// that hold a `current` log, at any depth, are left out. Call this before
    /// opening a log. Only unusable arguments are errors: what cannot be read
    /// is reported and skipped.
    pub fn count_earlier_runs(&self, prefix: &Path, current: &[&Path]) -> io::Result<()> {
        let Some(max) = self.policy.max_total_bytes else {
            return Err(io::Error::other("earlier log runs need a total size cap"));
        };
        // `Path` drops a trailing "/" or "/.", which would turn the directory
        // itself into the name to match, so look at the prefix as written.
        let written = prefix.as_os_str().as_encoded_bytes();
        let name = written.rsplit(|byte| *byte == b'/').next().unwrap_or(b"");
        let root = match prefix.parent() {
            Some(root) if prefix.is_absolute() && !matches!(name, b"" | b"." | b"..") => root,
            _ => {
                return Err(io::Error::other(
                    "earlier log runs need an absolute path prefix that ends in the start of a directory name",
                ));
            }
        };
        let current = current
            .iter()
            .map(|path| {
                let path = std::path::absolute(path)?;
                std::fs::canonicalize(path.parent().unwrap_or(&path))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut files = Vec::new();
        let runs = std::fs::read_dir(root)
            // Even a missing directory: the prefix is most likely mistyped.
            .inspect_err(|error| self.report_skipped(root, error));
        for run in runs.into_iter().flatten() {
            let Some(run) = self.readable(root, run) else {
                continue;
            };
            if !run.file_name().as_encoded_bytes().starts_with(name) {
                continue;
            }
            let path = run.path();
            let is_dir = run.file_type().map(|kind| kind.is_dir());
            if self.readable(&path, is_dir) != Some(true) {
                continue;
            }
            let Some(real) = self.readable(&path, std::fs::canonicalize(&path)) else {
                continue;
            };
            if current.iter().any(|log| log.starts_with(&real))
                // A run that stopped before it opened a log left nothing to keep.
                || std::fs::remove_dir(&path).is_ok()
            {
                continue;
            }
            for file in self
                .readable(&path, std::fs::read_dir(&path))
                .into_iter()
                .flatten()
            {
                let Some(file) = self.readable(&path, file) else {
                    continue;
                };
                let path = file.path();
                // Does not follow symbolic links.
                let found = file.metadata().and_then(|metadata| {
                    Ok((metadata.is_file(), metadata.len(), metadata.modified()?))
                });
                if let Some((true, bytes, modified)) = self.readable(&path, found) {
                    files.push(Segment::new(path, bytes, modified, true));
                }
            }
        }
        files.sort_by(|a, b| (a.closed_at, &a.path).cmp(&(b.closed_at, &b.path)));
        let mut ledger = self.ledger();
        ledger.total += files.iter().map(|file| file.bytes).sum::<u64>();
        ledger.closed.extend(files);
        ledger.make_room(0, max, &*self.report);
        Ok(())
    }
    /// What a scan step found. A failure is reported, unless the entry is just gone.
    fn readable<T>(&self, path: &Path, found: io::Result<T>) -> Option<T> {
        found
            .inspect_err(|error| {
                if error.kind() != io::ErrorKind::NotFound {
                    self.report_skipped(path, error);
                }
            })
            .ok()
    }
    fn report_skipped(&self, path: &Path, error: &io::Error) {
        (self.report)(
            serde_json::json!({"event":"log_earlier_run_skipped","path":path.to_string_lossy(),"error":error.to_string()}),
        );
    }
    /// Open a NEW log whose segments count towards this set.
    pub fn open(&self, base: PathBuf) -> io::Result<RotatingLog> {
        if base.file_name().is_none() {
            return Err(io::Error::other("log path needs a file name"));
        }
        let file = create(&base)?;
        Ok(RotatingLog {
            set: self.clone(),
            base,
            file,
            index: 0,
            size: 0,
            pending: Vec::new(),
        })
    }
}

pub struct RotatingLog {
    set: LogSet,
    base: PathBuf,
    file: File,
    index: u64,
    size: u64,
    pending: Vec<u8>,
}

fn create(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

impl RotatingLog {
    pub fn segment_path(&self, index: u64) -> PathBuf {
        if index == 0 {
            return self.base.clone();
        }
        let mut name = self.base.file_name().unwrap().to_os_string();
        name.push(format!(".{index:06}"));
        self.base.with_file_name(name)
    }
    fn rotate(&mut self) -> io::Result<()> {
        let next = create(&self.segment_path(self.index + 1))?;
        self.file.flush()?;
        let finished = std::mem::replace(&mut self.file, next);
        drop(finished);
        let mut ledger = self.set.ledger();
        for file in &mut ledger.closed {
            file.set_aside = false;
        }
        ledger.closed.push_back(Segment::new(
            self.segment_path(self.index),
            self.size,
            (self.set.clock)(),
            false,
        ));
        drop(ledger);
        self.index += 1;
        self.size = 0;
        Ok(())
    }
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if !self.pending.is_empty() {
            let len = self.pending.len() as u64;
            if self.size > 0 && self.size.saturating_add(len) > self.set.policy.segment_bytes {
                self.rotate()?;
            }
            // Counted before the write, so logs on other threads see it.
            let mut ledger = self.set.ledger();
            if let Some(max) = self.set.policy.max_total_bytes {
                // What retention removes anyway must not cost another file its place.
                self.set.expire(&mut ledger);
                ledger.make_room(len, max, &*self.set.report);
            }
            ledger.total += len;
            drop(ledger);
            self.file.write_all(&self.pending)?;
            self.file.flush()?;
            self.size += len;
            self.pending.clear();
        }
        self.set.expire(&mut self.set.ledger());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NOW_S: AtomicU64 = AtomicU64::new(1_000);
    fn clock() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(NOW_S.load(Ordering::SeqCst))
    }
    fn dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mag-rotating-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
    fn record(log: &mut RotatingLog, byte: u8, len: usize) {
        let mut line = vec![byte; len - 1];
        line.push(b'\n');
        // Two partial writes, as write_all may issue, then one flush.
        log.write_all(&line[..len / 2]).unwrap();
        log.write_all(&line[len / 2..]).unwrap();
        log.flush().unwrap();
    }
    fn policy(retention: Option<u64>) -> RotationPolicy {
        RotationPolicy {
            segment_bytes: MINIMUM_SEGMENT_BYTES,
            retention: retention.map(Duration::from_secs),
            max_total_bytes: None,
        }
    }
    fn open(base: PathBuf, policy: RotationPolicy) -> io::Result<RotatingLog> {
        LogSet::with_hooks(policy, clock, Arc::new(report_on_stderr))?.open(base)
    }
    /// A set capped at `segments` minimum-size segments, without retention.
    fn capped(segments: u64) -> LogSet {
        LogSet::new(RotationPolicy {
            max_total_bytes: Some(segments * MINIMUM_SEGMENT_BYTES),
            ..policy(None)
        })
        .unwrap()
    }
    type Lines = Arc<Mutex<Vec<serde_json::Value>>>;
    fn reporter() -> (Reporter, Lines) {
        let lines = Lines::default();
        let seen = Arc::clone(&lines);
        (Arc::new(move |line| seen.lock().unwrap().push(line)), lines)
    }
    /// File and size of each reported `event`, in order.
    fn files(lines: &Lines, event: &str) -> Vec<(PathBuf, u64)> {
        let lines = lines.lock().unwrap();
        lines
            .iter()
            .filter(|line| line["event"] == event)
            .map(|line| {
                (
                    line["file"].as_str().unwrap().into(),
                    line["bytes"].as_u64().unwrap(),
                )
            })
            .collect()
    }
    /// Put a directory in a log file's place: deleting the file then fails,
    /// for every user.
    fn block(path: &Path) {
        std::fs::remove_file(path).unwrap();
        std::fs::create_dir(path).unwrap();
    }
    fn unblock(path: &Path) {
        std::fs::remove_dir(path).unwrap();
        std::fs::write(path, b"").unwrap();
    }
    /// Bytes of every regular file below `path`.
    fn used(path: &Path) -> u64 {
        std::fs::read_dir(path)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let metadata = entry.metadata().unwrap();
                if metadata.is_dir() {
                    used(&entry.path())
                } else {
                    metadata.len()
                }
            })
            .sum()
    }
    fn earlier_file(path: PathBuf, len: usize, modified_s: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![b'x'; len]).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(modified_s))
            .unwrap();
    }

    #[test]
    fn rotates_between_whole_records_and_never_overwrites() {
        let root = dir("rotate");
        let base = root.join("events.jsonl");
        let mut log = open(base.clone(), policy(None)).unwrap();
        let record_len = 40_000;
        for byte in *b"abc" {
            record(&mut log, byte, record_len);
        }
        let first = std::fs::read(&base).unwrap();
        let second = std::fs::read(log.segment_path(1)).unwrap();
        let third = std::fs::read(log.segment_path(2)).unwrap();
        assert_eq!(first.len(), record_len);
        assert!(first.iter().take(record_len - 1).all(|b| *b == b'a'));
        assert!(second.starts_with(b"bbbb") && second.ends_with(b"b\n"));
        assert!(third.starts_with(b"cccc"));
        assert_eq!(
            log.segment_path(1).file_name().unwrap(),
            "events.jsonl.000001"
        );
        // An oversized record still lands whole, in a segment of its own.
        record(&mut log, b'd', 70_000);
        assert_eq!(std::fs::read(log.segment_path(3)).unwrap().len(), 70_000);
        // A pre-existing next segment is never overwritten.
        std::fs::write(log.segment_path(4), b"keep").unwrap();
        log.write_all(b"e\n").unwrap();
        assert!(log.flush().is_err());
        assert_eq!(std::fs::read(log.segment_path(4)).unwrap(), b"keep");
        assert!(open(base, policy(None)).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retention_removes_only_expired_closed_segments() {
        let root = dir("retain");
        let base = root.join("events.jsonl");
        NOW_S.store(1_000, Ordering::SeqCst);
        let mut log = open(base.clone(), policy(Some(600))).unwrap();
        record(&mut log, b'a', 40_000);
        record(&mut log, b'b', 40_000); // closes segment 0 at t=1000
        NOW_S.store(1_300, Ordering::SeqCst);
        record(&mut log, b'c', 40_000); // closes segment 1 at t=1300
        NOW_S.store(1_599, Ordering::SeqCst);
        log.flush().unwrap();
        assert!(base.exists());
        NOW_S.store(1_600, Ordering::SeqCst);
        log.flush().unwrap();
        assert!(!base.exists(), "segment 0 expired");
        assert!(log.segment_path(1).exists());
        assert!(log.segment_path(2).exists(), "active segment is kept");
        NOW_S.store(100_000, Ordering::SeqCst);
        log.flush().unwrap();
        assert!(!log.segment_path(1).exists());
        assert!(
            log.segment_path(2).exists(),
            "active segment is never removed"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_unusable_policies() {
        assert!(
            RotationPolicy {
                segment_bytes: 1024,
                ..policy(None)
            }
            .validate()
            .is_err()
        );
        assert!(policy(Some(0)).validate().is_err());
        assert!(policy(Some(1)).validate().is_ok());
    }

    #[test]
    fn size_cap_removes_the_oldest_closed_segments_first() {
        let root = dir("cap");
        let max = 4 * MINIMUM_SEGMENT_BYTES;
        let mut log = capped(4).open(root.join("events.jsonl")).unwrap();
        // Two records a segment: the fifth segment needs the first one's room.
        for _ in 0..8 {
            record(&mut log, b'a', 32_768);
        }
        assert_eq!(used(&root), max, "a full cap is allowed");
        assert!(log.segment_path(0).exists());
        for _ in 0..40 {
            record(&mut log, b'b', 32_768);
            assert!(used(&root) <= max);
        }
        assert_eq!(log.index, 23);
        assert!((0..20).all(|index| !log.segment_path(index).exists()));
        assert!((20..24).all(|index| log.segment_path(index).exists()));
        // The active segment stays, even when one record alone passes the cap.
        record(&mut log, b'c', max as usize + 1);
        assert_eq!(used(&root), max + 1);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        // The next record closes that segment, which can then make room.
        record(&mut log, b'd', 100);
        assert_eq!(used(&root), 100);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn size_cap_acts_only_on_overflow_and_reports_each_removal() {
        static CAP_NOW_S: AtomicU64 = AtomicU64::new(100);
        let root = dir("last-resort");
        let (report, lines) = reporter();
        let removed = || files(&lines, "log_removed_by_size_cap");
        let set = LogSet::with_hooks(
            RotationPolicy {
                max_total_bytes: Some(3 * MINIMUM_SEGMENT_BYTES),
                ..policy(Some(600))
            },
            || SystemTime::UNIX_EPOCH + Duration::from_secs(CAP_NOW_S.load(Ordering::SeqCst)),
            report,
        )
        .unwrap();
        let earlier = root.join("run.old/events.jsonl");
        earlier_file(earlier.clone(), 60_000, 1);
        let base = root.join("run.new/events.jsonl");
        std::fs::create_dir(base.parent().unwrap()).unwrap();
        set.count_earlier_runs(&root.join("run."), &[&base])
            .unwrap();
        let mut log = set.open(base.clone()).unwrap();
        record(&mut log, b'a', 65_536);
        record(&mut log, b'b', 65_536);
        assert!(removed().is_empty(), "everything still fits");
        // Retention makes the room here, so the earlier run stays.
        CAP_NOW_S.store(700, Ordering::SeqCst);
        record(&mut log, b'c', 65_536);
        assert!(!base.exists() && earlier.exists());
        assert!(removed().is_empty(), "retention is not reported");
        // Now it would overflow: the earlier run goes, then this run's oldest.
        record(&mut log, b'd', 65_536);
        record(&mut log, b'e', 65_536);
        assert_eq!(
            removed(),
            [(earlier, 60_000), (log.segment_path(1), 65_536)]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn logs_of_one_set_share_the_cap_and_never_lose_an_active_segment() {
        let root = dir("shared");
        let other = dir("shared-other");
        let set = capped(3);
        let mut events = set.open(root.join("events.jsonl")).unwrap();
        let mut ticks = set.open(other.join("ticks.jsonl")).unwrap();
        record(&mut ticks, b't', 60_000);
        for round in 0..30 {
            record(&mut events, b'e', 30_000);
            if round % 5 == 0 {
                record(&mut ticks, b't', 3_000);
            }
            assert!(used(&root) + used(&other) <= 3 * MINIMUM_SEGMENT_BYTES);
            assert!(events.segment_path(events.index).exists());
            assert!(ticks.segment_path(ticks.index).exists());
        }
        assert!(ticks.index > 0 && !ticks.segment_path(0).exists());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn earlier_runs_count_towards_the_cap_and_go_oldest_first() {
        let root = dir("earlier");
        let current = root.join("run.now");
        std::fs::create_dir(&current).unwrap();
        std::fs::create_dir(root.join("run.empty")).unwrap();
        // The older run sorts last by name; age decides, not the name.
        earlier_file(root.join("run.z/events.jsonl"), 60_000, 10);
        earlier_file(root.join("run.z/events.jsonl.000001"), 60_000, 20);
        earlier_file(root.join("run.a/events.jsonl"), 60_000, 30);
        earlier_file(root.join("run.a/events.jsonl.000001"), 60_000, 40);
        // Nothing outside the run directories is counted or removed.
        earlier_file(root.join("run.file"), 300_000, 1);
        earlier_file(root.join("other/events.jsonl"), 300_000, 1);
        std::os::unix::fs::symlink(root.join("other"), root.join("run.link")).unwrap();
        std::os::unix::fs::symlink(
            root.join("other/events.jsonl"),
            root.join("run.a/link.jsonl"),
        )
        .unwrap();

        let base = current.join("events.jsonl");
        let set = capped(3);
        set.count_earlier_runs(&root.join("run."), &[&base])
            .unwrap();
        // 240000 bytes were left and 196608 fit: the oldest file went at once.
        assert!(!root.join("run.z/events.jsonl").exists());
        assert!(root.join("run.z/events.jsonl.000001").exists());
        assert!(!root.join("run.empty").exists());
        assert!(current.exists());

        let mut log = set.open(base.clone()).unwrap();
        let runs = || used(&current) + used(&root.join("run.a"));
        record(&mut log, b'n', 40_000);
        assert!(!root.join("run.z").exists(), "an emptied run is removed");
        assert!(root.join("run.a/events.jsonl").exists());
        for _ in 0..3 {
            record(&mut log, b'n', 40_000);
            assert!(runs() <= 3 * MINIMUM_SEGMENT_BYTES + 200, "link size aside");
        }
        // Both earlier files went before any segment of this run.
        assert!(!root.join("run.a/events.jsonl").exists());
        assert!(!root.join("run.a/events.jsonl.000001").exists());
        assert!(base.exists());
        for _ in 0..20 {
            record(&mut log, b'n', 40_000);
        }
        assert!(!base.exists());
        assert_eq!(
            std::fs::metadata(root.join("run.file")).unwrap().len(),
            300_000
        );
        assert_eq!(used(&root.join("other")), 300_000);
        assert!(root.join("run.link").symlink_metadata().is_ok());
        assert!(root.join("run.a/link.jsonl").symlink_metadata().is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_restarts_stay_below_the_cap() {
        let root = dir("restarts");
        for run in 0..6 {
            let base = root.join(format!("run.{run}/events.jsonl"));
            std::fs::create_dir(base.parent().unwrap()).unwrap();
            let set = capped(4);
            set.count_earlier_runs(&root.join("run."), &[&base])
                .unwrap();
            let mut log = set.open(base).unwrap();
            for _ in 0..5 {
                record(&mut log, b'r', 30_000);
                assert!(used(&root) <= 4 * MINIMUM_SEGMENT_BYTES);
            }
        }
        // What is left is this run and the end of the one before it.
        assert_eq!(used(&root.join("run.5")), 150_000);
        assert_eq!(used(&root.join("run.4")), 90_000);
        assert!(!root.join("run.3").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retention_leaves_earlier_runs_alone() {
        let root = dir("earlier-retention");
        earlier_file(root.join("run.a/events.jsonl"), 1_000, 1);
        let base = root.join("events.jsonl");
        let set = LogSet::new(RotationPolicy {
            max_total_bytes: Some(4 * MINIMUM_SEGMENT_BYTES),
            ..policy(Some(1))
        })
        .unwrap();
        set.count_earlier_runs(&root.join("run."), &[&base])
            .unwrap();
        record(&mut set.open(base).unwrap(), b'n', 1_000);
        assert!(root.join("run.a/events.jsonl").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn earlier_runs_need_a_cap_and_an_absolute_named_prefix() {
        let uncapped = LogSet::new(policy(None)).unwrap();
        assert!(
            uncapped
                .count_earlier_runs(Path::new("/run."), &[])
                .is_err()
        );
        for prefix in ["run.", "/", "/synthetic/.."] {
            assert!(
                capped(2)
                    .count_earlier_runs(Path::new(prefix), &[])
                    .is_err()
            );
        }
    }

    #[test]
    fn a_failed_delete_never_fails_either_log() {
        static STUCK_NOW_S: AtomicU64 = AtomicU64::new(1);
        let segment = MINIMUM_SEGMENT_BYTES;
        for (case, (retention, cap)) in [
            (Some(600), None),
            (Some(600), Some(4 * segment)),
            (None, Some(4 * segment)),
        ]
        .into_iter()
        .enumerate()
        {
            for broken in ["events.jsonl", "ticks.jsonl"] {
                let root = dir(&format!("stuck-{case}-{broken}"));
                let (report, lines) = reporter();
                let set = LogSet::with_hooks(
                    RotationPolicy {
                        max_total_bytes: cap,
                        ..policy(retention)
                    },
                    || {
                        SystemTime::UNIX_EPOCH
                            + Duration::from_secs(STUCK_NOW_S.load(Ordering::SeqCst))
                    },
                    report,
                )
                .unwrap();
                let mut events = set.open(root.join("events.jsonl")).unwrap();
                let mut ticks = set.open(root.join("ticks.jsonl")).unwrap();
                for _ in 0..2 {
                    record(&mut events, b'e', segment as usize);
                    record(&mut ticks, b't', segment as usize);
                }
                let stuck = root.join(broken);
                block(&stuck);
                for _ in 0..10 {
                    STUCK_NOW_S.fetch_add(601, Ordering::SeqCst);
                    // `record` fails the test if a log refuses the record.
                    record(&mut ticks, b't', segment as usize);
                    record(&mut events, b'e', segment as usize);
                }
                assert_eq!(
                    files(&lines, "log_removal_failed"),
                    [(stuck.clone(), segment)],
                    "reported once"
                );
                assert!(stuck.exists());
                // It is tried again once a later segment closes.
                unblock(&stuck);
                record(&mut ticks, b't', segment as usize);
                assert!(!stuck.exists());
                std::fs::remove_dir_all(root).unwrap();
            }
        }
    }

    #[test]
    fn a_file_the_cap_cannot_delete_is_set_aside_and_still_counted() {
        let root = dir("aside");
        let (report, lines) = reporter();
        let set = LogSet::with_hooks(capped(3).policy, clock, report).unwrap();
        let old = root.join("run.old/events.jsonl");
        earlier_file(old.clone(), 65_536, 1);
        let base = root.join("run.new/events.jsonl");
        std::fs::create_dir(base.parent().unwrap()).unwrap();
        set.count_earlier_runs(&root.join("run."), &[&base])
            .unwrap();
        block(&old);
        let mut log = set.open(base).unwrap();
        record(&mut log, b'a', 65_536);
        record(&mut log, b'b', 65_536);
        // The earlier run's file is stuck, so the next oldest makes the room.
        record(&mut log, b'c', 65_536);
        assert!(!log.segment_path(0).exists());
        assert_eq!(set.ledger().total, 3 * MINIMUM_SEGMENT_BYTES);
        // With nothing left to delete, the record is written past the cap.
        block(&log.segment_path(1));
        block(&log.segment_path(2));
        record(&mut log, b'd', 65_536);
        assert_eq!(std::fs::read(log.segment_path(3)).unwrap().len(), 65_536);
        assert_eq!(set.ledger().total, 4 * MINIMUM_SEGMENT_BYTES);
        assert_eq!(
            files(&lines, "log_removal_failed"),
            [
                (old.clone(), 65_536),
                (log.segment_path(1), 65_536),
                (log.segment_path(2), 65_536)
            ]
        );
        // Once they can be deleted, the total returns below the cap.
        unblock(&old);
        unblock(&log.segment_path(1));
        unblock(&log.segment_path(2));
        record(&mut log, b'e', 65_536);
        assert!(!old.exists() && !log.segment_path(1).exists());
        assert!(log.segment_path(2).exists());
        assert_eq!(set.ledger().total, 3 * MINIMUM_SEGMENT_BYTES);
        assert_eq!(files(&lines, "log_removal_failed").len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_scan_of_earlier_runs_is_reported_and_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let root = dir("scan");
        let base = root.join("events.jsonl");
        let (report, lines) = reporter();
        let set = LogSet::with_hooks(capped(3).policy, clock, report).unwrap();
        let skipped = || -> Vec<PathBuf> {
            let lines = lines.lock().unwrap();
            lines
                .iter()
                .map(|line| {
                    assert_eq!(line["event"], "log_earlier_run_skipped");
                    assert!(line["error"].is_string());
                    line["path"].as_str().unwrap().into()
                })
                .collect()
        };
        // A missing directory is most likely a mistyped prefix.
        set.count_earlier_runs(&root.join("missing/run."), &[&base])
            .unwrap();
        assert_eq!(skipped(), [root.join("missing")]);
        std::fs::write(root.join("file"), b"").unwrap();
        set.count_earlier_runs(&root.join("file/run."), &[&base])
            .unwrap();
        assert_eq!(skipped(), [root.join("missing"), root.join("file")]);

        earlier_file(root.join("run.a/events.jsonl"), 1_000, 1);
        earlier_file(root.join("run.b/events.jsonl"), 2_000, 1);
        let locked = root.join("run.a");
        let mode = |mode| {
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        // Root reads it all the same; there is no failure to see then.
        let readable = std::fs::read_dir(&locked).is_ok();
        let counted = set.count_earlier_runs(&root.join("run."), &[&base]);
        mode(0o700);
        counted.unwrap();
        if !readable {
            assert_eq!(skipped()[2..], *std::slice::from_ref(&locked));
            assert_eq!(set.ledger().total, 2_000);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_prefix_must_name_run_directories_and_never_covers_the_current_log() {
        let root = dir("prefix");
        let base = root.join("logs/run.now/events.jsonl");
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        let kept = root.join("logs/kept.json");
        earlier_file(kept.clone(), 300_000, 1);
        for ending in ["logs/", "logs/.", "logs/..", "logs//"] {
            let prefix = PathBuf::from(format!("{}/{ending}", root.display()));
            assert!(
                capped(2).count_earlier_runs(&prefix, &[&base]).is_err(),
                "{ending}"
            );
            assert!(kept.exists(), "{ending}");
        }
        // Every directory above the current log is left alone too.
        capped(2)
            .count_earlier_runs(&root.join("lo"), &[&base])
            .unwrap();
        assert!(kept.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_threads_stay_below_a_cap_that_is_no_multiple_of_the_segment_size() {
        let root = dir("threads");
        let max = 2 * MINIMUM_SEGMENT_BYTES + 12_345;
        let (report, lines) = reporter();
        let set = LogSet::with_hooks(
            RotationPolicy {
                max_total_bytes: Some(max),
                ..policy(None)
            },
            clock,
            report,
        )
        .unwrap();
        std::thread::scope(|scope| {
            for (name, len) in [("events.jsonl", 9_001), ("ticks.jsonl", 701)] {
                let mut log = set.open(root.join(name)).unwrap();
                let (set, root) = (&set, &root);
                scope.spawn(move || {
                    for _ in 0..600 {
                        record(&mut log, b'r', len);
                        // Nobody adds or deletes bytes unnoticed under the lock.
                        let ledger = set.ledger();
                        assert!(used(root) <= ledger.total);
                        assert!(ledger.total <= max);
                    }
                });
            }
        });
        assert_eq!(
            used(&root),
            set.ledger().total,
            "every byte is accounted for"
        );
        let removed = files(&lines, "log_removed_by_size_cap");
        assert!(removed.len() > 50);
        assert!(
            removed
                .iter()
                .any(|(path, _)| path.ends_with("ticks.jsonl"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn size_cap_must_hold_two_segments() {
        let with = |max| {
            RotationPolicy {
                max_total_bytes: Some(max),
                ..policy(None)
            }
            .validate()
        };
        assert!(with(0).is_err());
        assert!(with(2 * MINIMUM_SEGMENT_BYTES - 1).is_err());
        assert!(with(2 * MINIMUM_SEGMENT_BYTES).is_ok());
    }
}
