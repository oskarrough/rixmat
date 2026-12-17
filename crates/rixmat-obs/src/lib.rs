//! Local diagnostics. Only `rixmat*` targets are recorded. Use literal labels:
//! `tracing::info!(cat="sync", op="open_room", ms=14.2, msg="room opened")`.
//! Never put user data, bodies or credentials in labels, thread names or panics.
//! Free-form tracing messages, Debug values and unlisted fields are discarded.
#![forbid(unsafe_code)]

mod perf;
pub use perf::{PerfSnapshot, PerfTracker, Stats, record, snapshot};

use chrono::Utc;
use serde_json::{Value, json};
use std::{
    backtrace::Backtrace,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex},
};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context, prelude::*};

/// Errors may contain whole request or response bodies. Keep only known classes.
pub fn redact_error(error: &str) -> &'static str {
    match error {
        "timeout" => "timeout",
        "connection refused" => "connection refused",
        "permission denied" => "permission denied",
        _ => "[redacted]",
    }
}

fn file(path: &Path, append: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true).append(append).create(append).create_new(!append).open(path)
}

/// Install once at startup. The subscriber keeps logging after the handle drops.
pub fn init(obs_dir: impl AsRef<Path>, app_version: &str) -> io::Result<Logger> {
    let logger = Logger::new(obs_dir.as_ref(), app_version, 5 * 1024 * 1024)?;
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(logger.clone()))
        .map_err(io::Error::other)?;
    perf::start(logger.clone());
    Ok(logger)
}

#[derive(Clone)]
pub struct Logger(Arc<Sink>);
struct Sink {
    path: std::path::PathBuf,
    version: String,
    cap: u64,
    writer: Mutex<File>,
}
impl Logger {
    fn new(dir: &Path, version: &str, cap: u64) -> io::Result<Self> {
        let logs = dir.join("logs");
        fs::create_dir_all(&logs)?;
        let path = logs.join("events.jsonl");
        let writer = Mutex::new(file(&path, true)?);
        Ok(Self(Arc::new(Sink { path, version: version.into(), cap, writer })))
    }
    fn write(&self, mut record: Value) -> io::Result<()> {
        let sink = &self.0;
        record["ts"] = json!(Utc::now().to_rfc3339());
        record["app_version"] = json!(sink.version);
        let mut line = serde_json::to_vec(&record)?;
        line.push(b'\n');
        let mut output = sink.writer.lock().map_err(|_| io::Error::other("log lock poisoned"))?;
        let len = output.metadata()?.len();
        if len > 0 && len + line.len() as u64 > sink.cap {
            let previous = sink.path.with_extension("jsonl.1");
            if previous.try_exists()? {
                fs::rename(&previous, sink.path.with_extension("jsonl.2"))?;
            }
            fs::rename(&sink.path, &previous)?;
            *output = file(&sink.path, true)?;
        }
        output.write_all(&line)
    }
    /// Call from a timer or on demand. One flat row per series.
    pub fn summary(&self, s: &PerfSnapshot) -> io::Result<()> {
        for (name, stats) in
            std::iter::once(("frame", &s.frames)).chain(s.operations.iter().map(|(k, v)| (*k, v)))
        {
            self.write(json!({
                "lvl": "INFO", "cat": "perf", "op": name, "msg": "summary",
                "rss_mb": s.rss_mb, "threads": s.threads, "count": stats.count,
                "p50_ms": stats.p50_ms, "p95_ms": stats.p95_ms, "max_ms": stats.max_ms,
            }))?;
        }
        Ok(())
    }
}

struct Fields(Value);
impl Visit for Fields {
    fn record_str(&mut self, f: &Field, v: &str) {
        match f.name() {
            "cat" | "op" | "msg" if v.len() <= 128 => self.0[f.name()] = json!(v),
            "error" => self.0["error"] = json!(redact_error(v)),
            _ => {}
        }
    }
    fn record_u64(&mut self, f: &Field, v: u64) {
        if matches!(f.name(), "ms" | "count" | "status") {
            self.0[f.name()] = json!(v);
        }
    }
    fn record_i64(&mut self, f: &Field, v: i64) {
        if let Ok(v) = v.try_into() {
            self.record_u64(f, v);
        }
    }
    fn record_f64(&mut self, f: &Field, v: f64) {
        if f.name() == "ms" && v.is_finite() {
            self.0["ms"] = json!(v);
        }
    }
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}
impl<S: Subscriber> Layer<S> for Logger {
    fn enabled(&self, meta: &tracing::Metadata<'_>, _: Context<'_, S>) -> bool {
        meta.is_event() && meta.target().starts_with("rixmat")
    }
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        let mut fields = Fields(json!({"lvl":meta.level().as_str(),"cat":meta.target()}));
        event.record(&mut fields);
        let _ = self.write(fields.0);
    }
}

/// Install once. Preserve the existing hook, including its stderr diagnostics.
pub fn install_panic_hook(obs_dir: impl AsRef<Path>, app_version: &str) -> io::Result<()> {
    let dir = obs_dir.as_ref().join("crashes");
    fs::create_dir_all(&dir)?;
    let version = app_version.to_owned();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let now = Utc::now();
        let path = dir.join(format!("crash-{}.json", now.format("%Y%m%dT%H%M%S%.9fZ")));
        if let Ok(out) = file(&path, false) {
            // Formatted panic payloads can embed arbitrary user data.
            let message = info.payload().downcast_ref::<&'static str>().copied().unwrap_or("[redacted]");
            let record = json!({
                "ts": now.to_rfc3339(), "app_version": version, "msg": message,
                "location": info.location().map(ToString::to_string),
                "thread": std::thread::current().name(),
                "backtrace": Backtrace::force_capture().to_string(),
            });
            let _ = serde_json::to_writer(out, &record);
        }
        previous(info);
    }));
    Ok(())
}

#[cfg(test)]
mod tests;
