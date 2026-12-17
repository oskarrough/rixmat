use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Default)]
pub struct Stats {
    pub count: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}
#[derive(Debug)]
pub struct PerfSnapshot {
    pub frames: Stats,
    pub operations: BTreeMap<&'static str, Stats>,
    pub rss_mb: Option<f64>,
    pub threads: Option<usize>,
}

#[derive(Default)]
struct Window(VecDeque<f64>);
impl Window {
    fn add(&mut self, ms: f64) {
        if !ms.is_finite() || ms < 0.0 {
            return;
        }
        if self.0.len() == 256 {
            self.0.pop_front();
        }
        self.0.push_back(ms);
    }
    fn stats(&self) -> Stats {
        let count = self.0.len();
        if count == 0 {
            return Stats::default();
        }
        let mut values: Vec<_> = self.0.iter().copied().collect();
        values.sort_unstable_by(f64::total_cmp);
        let percentile = |p: usize| values[(count * p).div_ceil(100) - 1];
        Stats { count, p50_ms: percentile(50), p95_ms: percentile(95), max_ms: percentile(100) }
    }
}

/// Last 256 valid samples per series, up to 32 fixed operation labels.
#[derive(Default)]
pub struct PerfTracker {
    frames: Window,
    operations: BTreeMap<&'static str, Window>,
}
impl PerfTracker {
    pub fn frame(&mut self, ms: f64) {
        self.frames.add(ms);
    }
    pub fn operation(&mut self, name: &'static str, ms: f64) {
        if name != "frame"
            && name.len() <= 64
            && (self.operations.len() < 32 || self.operations.contains_key(name))
        {
            self.operations.entry(name).or_default().add(ms);
        }
    }
    /// Samples process memory and thread count only on demand, not per frame.
    pub fn snapshot(&self) -> PerfSnapshot {
        let rss_mb = procwatch::memory_usage().resident.map(|bytes| bytes as f64 / 1048576.0);
        #[cfg(target_os = "linux")]
        let threads = std::fs::read_to_string("/proc/self/status").ok().and_then(|status| {
            status.lines().find_map(|line| line.strip_prefix("Threads:")?.trim().parse().ok())
        });
        #[cfg(not(target_os = "linux"))]
        let threads = procwatch::snapshot().map(|s| s.threads.len());
        PerfSnapshot {
            frames: self.frames.stats(),
            operations: self.operations.iter().map(|(&name, w)| (name, w.stats())).collect(),
            rss_mb,
            threads,
        }
    }
}

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static LIVE: OnceLock<Mutex<PerfTracker>> = OnceLock::new();

pub(super) fn start(logger: super::Logger) {
    LIVE.get_or_init(Mutex::default);
    let _ = std::thread::Builder::new().name("perf".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(60));
            if let Some(s) = snapshot() {
                let _ = logger.summary(&s);
            }
        }
    });
}

/// No tracker or process reads in fake mode, tests or standalone SDK clients.
pub fn snapshot() -> Option<PerfSnapshot> {
    Some(LIVE.get()?.lock().ok()?.snapshot())
}

/// Fixed labels only. Never pass an error payload or user-provided identifier.
pub fn record(op: &'static str, elapsed: Duration, failed: bool) {
    let Some(live) = LIVE.get() else { return };
    let ms = elapsed.as_secs_f64() * 1000.0;
    if let Ok(mut tracker) = live.lock() {
        if op == "frame" {
            tracker.frame(ms);
        } else {
            tracker.operation(op, ms);
        }
    }
    if failed {
        tracing::error!(cat = "perf", op, ms, msg = "failed");
    } else if ms > 50.0 {
        tracing::warn!(cat = "perf", op, ms, msg = "slow");
    }
}
