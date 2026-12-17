//! Global sync progress state, exposed via GET /api/progress for the UI progress dialog.

use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub running: bool,
    pub phase: String,
    pub current: String,
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub started_ms: u128,
    pub finished_ms: u128,
    pub error: Option<String>,
}

static ST: OnceLock<Mutex<Progress>> = OnceLock::new();

fn st() -> &'static Mutex<Progress> {
    ST.get_or_init(|| Mutex::new(Progress::default()))
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn begin() {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    *g = Progress { running: true, phase: "准备中".into(), current: String::new(), done: 0, total: 0,
        bytes_done: 0, bytes_total: 0, started_ms: now_ms(), finished_ms: 0, error: None };
}

pub fn phase(name: &str, total: usize) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.phase = name.to_string();
    g.done = 0;
    g.total = total;
    g.current.clear();
}

pub fn set_total(total: usize) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.total = total;
}

pub fn tick(current: &str) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.done += 1;
    g.current = current.to_string();
}

pub fn add_bytes(n: u64) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.bytes_done += n;
}

pub fn note(current: &str) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.current = current.to_string();
}

pub fn finish_ok() {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.running = false;
    g.phase = "完成".into();
    g.done = g.total;
    g.finished_ms = now_ms();
}

pub fn finish_err(msg: &str) {
    let mut g = st().lock().unwrap_or_else(|e| e.into_inner());
    g.running = false;
    g.error = Some(msg.to_string());
    g.finished_ms = now_ms();
}

pub fn snapshot() -> serde_json::Value {
    let g = st().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let elapsed = if g.finished_ms > 0 { g.finished_ms.saturating_sub(g.started_ms) } else if g.started_ms > 0 { now_ms().saturating_sub(g.started_ms) } else { 0 };
    serde_json::json!({
        "running": g.running,
        "phase": g.phase,
        "current": g.current,
        "done": g.done,
        "total": g.total,
        "bytes_done": g.bytes_done,
        "bytes_total": g.bytes_total,
        "elapsed_ms": elapsed,
        "error": g.error,
    })
}
