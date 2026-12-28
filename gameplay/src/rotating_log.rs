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
}

#[derive(Default)]
struct Ledger {
    /// Files of earlier runs, oldest first. Only the cap removes them.
    earlier: VecDeque<Segment>,
    /// This process's closed segments, oldest first.
    closed: VecDeque<Segment>,
    /// Bytes in `earlier`, `closed` and the active segments.
    total: u64,
}

/// Told the path and size of each file the size cap removes.
type CapReporter = Arc<dyn Fn(&Path, u64) + Send + Sync>;

fn report_on_stderr(file: &Path, bytes: u64) {
    let _ = writeln!(
        io::stderr().lock(),
        "{}",
        serde_json::json!({"event":"log_removed_by_size_cap","file":file.to_string_lossy(),"bytes":bytes})
    );
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl Ledger {
    /// Remove the oldest files until `bytes` more fit below `max`.
    fn make_room(&mut self, bytes: u64, max: u64, report: &dyn Fn(&Path, u64)) -> io::Result<()> {
        while self.total.saturating_add(bytes) > max {
            let from_earlier = !self.earlier.is_empty();
            let files = if from_earlier {
                &mut self.earlier
            } else {
                &mut self.closed
            };
            let Some(oldest) = files.front() else {
                break;
            };
            remove(&oldest.path)?;
            report(&oldest.path, oldest.bytes);
            if from_earlier {
                // Succeeds only for the run directory's last file.
                let _ = std::fs::remove_dir(oldest.path.parent().unwrap());
            }
            self.total -= oldest.bytes;
            files.pop_front();
        }
        Ok(())
    }
    fn expire(&mut self, retention: Duration, now: SystemTime) -> io::Result<()> {
        while let Some(oldest) = self.closed.front() {
            let expired = now
                .duration_since(oldest.closed_at)
                .is_ok_and(|age| age >= retention);
            if !expired {
                break;
            }
            remove(&oldest.path)?;
            self.total -= oldest.bytes;
            self.closed.pop_front();
        }
        Ok(())
    }
}

/// The logs of one process, held to one rotation policy together.
#[derive(Clone)]
pub struct LogSet {
    policy: RotationPolicy,
    clock: fn() -> SystemTime,
    report: CapReporter,
    ledger: Arc<Mutex<Ledger>>,
}

impl LogSet {
    pub fn new(policy: RotationPolicy) -> io::Result<Self> {
        Self::with_hooks(policy, SystemTime::now, Arc::new(report_on_stderr))
    }
    fn with_hooks(
        policy: RotationPolicy,
        clock: fn() -> SystemTime,
        report: CapReporter,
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
    fn expire(&self, ledger: &mut Ledger) -> io::Result<()> {
        match self.policy.retention {
            Some(retention) => ledger.expire(retention, (self.clock)()),
            None => Ok(()),
        }
    }
    /// Count the files of earlier runs towards the size cap, oldest first.
    ///
    /// Each run has its own directory, named `prefix` plus a suffix. Only
    /// regular files directly inside such a directory are counted, and only
    /// those can ever be removed; symbolic links are not followed. The
    /// directories of `current` logs are left out. Call this before opening a log.
    pub fn count_earlier_runs(&self, prefix: &Path, current: &[&Path]) -> io::Result<()> {
        let Some(max) = self.policy.max_total_bytes else {
            return Err(io::Error::other("earlier log runs need a total size cap"));
        };
        let (Some(root), Some(name)) = (
            prefix.parent().filter(|_| prefix.is_absolute()),
            prefix.file_name(),
        ) else {
            return Err(io::Error::other(
                "earlier log runs need an absolute path prefix",
            ));
        };
        let current = current
            .iter()
            .map(|path| {
                let path = std::path::absolute(path)?;
                std::fs::canonicalize(path.parent().unwrap_or(&path))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut files = Vec::new();
        for run in std::fs::read_dir(root)? {
            let run = run?;
            let path = run.path();
            if !run
                .file_name()
                .as_encoded_bytes()
                .starts_with(name.as_encoded_bytes())
                || !run.file_type()?.is_dir()
                || current.contains(&std::fs::canonicalize(&path)?)
                // A run that stopped before it opened a log left nothing to keep.
                || std::fs::remove_dir(&path).is_ok()
            {
                continue;
            }
            for file in std::fs::read_dir(&path)? {
                let file = file?;
                let metadata = file.metadata()?; // does not follow symbolic links
                if metadata.is_file() {
                    files.push(Segment {
                        path: file.path(),
                        bytes: metadata.len(),
                        closed_at: metadata.modified()?,
                    });
                }
            }
        }
        files.sort_by(|a, b| (a.closed_at, &a.path).cmp(&(b.closed_at, &b.path)));
        let mut ledger = self.ledger();
        ledger.total += files.iter().map(|file| file.bytes).sum::<u64>();
        ledger.earlier.extend(files);
        ledger.make_room(0, max, &*self.report)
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
        ledger.closed.push_back(Segment {
            path: self.segment_path(self.index),
            bytes: self.size,
            closed_at: (self.set.clock)(),
        });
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
                self.set.expire(&mut ledger)?;
                ledger.make_room(len, max, &*self.set.report)?;
            }
            ledger.total += len;
            drop(ledger);
            self.file.write_all(&self.pending)?;
            self.file.flush()?;
            self.size += len;
            self.pending.clear();
        }
        self.set.expire(&mut self.set.ledger())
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
        let removed = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&removed);
        let set = LogSet::with_hooks(
            RotationPolicy {
                max_total_bytes: Some(3 * MINIMUM_SEGMENT_BYTES),
                ..policy(Some(600))
            },
            || SystemTime::UNIX_EPOCH + Duration::from_secs(CAP_NOW_S.load(Ordering::SeqCst)),
            Arc::new(move |path: &Path, bytes| {
                seen.lock().unwrap().push((path.to_path_buf(), bytes));
            }),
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
        assert!(removed.lock().unwrap().is_empty(), "everything still fits");
        // Retention makes the room here, so the earlier run stays.
        CAP_NOW_S.store(700, Ordering::SeqCst);
        record(&mut log, b'c', 65_536);
        assert!(!base.exists() && earlier.exists());
        assert!(
            removed.lock().unwrap().is_empty(),
            "retention is not reported"
        );
        // Now it would overflow: the earlier run goes, then this run's oldest.
        record(&mut log, b'd', 65_536);
        record(&mut log, b'e', 65_536);
        assert_eq!(
            *removed.lock().unwrap(),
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
