//! Sidecar state db (schema sync_zip_rust.state/1) — §5.5 of PRD.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use crate::index::{atomic_write, join_rel};

pub const SCHEMA: &str = "sync_zip_rust.state/1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BaseEntry {
    pub size: u64,
    pub mtime: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc32: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zip_crc: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zip_csize: Option<u64>,
    #[serde(default)]
    pub state: String, // "file" | "dir"
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunOp {
    pub action: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub ok: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunRecord {
    pub run_id: u64,
    pub started_unix: i64,
    pub finished_unix: i64,
    pub variant: String,
    pub compare_variant: String,
    pub ok: bool,
    pub summary: serde_json::Value,
    pub ops: Vec<RunOp>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LastSync {
    pub run_id: u64,
    pub ts_unix: i64,
    pub ok: bool,
    pub variant: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionRec {
    pub path: String,
    pub version_path: String,
    pub run_id: u64,
    pub reason: String,
    pub size: u64,
    pub crc32: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub schema: String,
    pub pair_id: String,
    pub left_root: String,
    pub right_zip: String,
    pub zip_identity: ZipIdentity,
    pub run_counter: u64,
    #[serde(default)]
    pub last_sync: Option<LastSync>,
    #[serde(default)]
    pub base: BTreeMap<String, BaseEntry>,
    #[serde(default)]
    pub history: Vec<RunRecord>,
    #[serde(default)]
    pub versions: Vec<VersionRec>,
    #[serde(default)]
    pub last_compare: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ZipIdentity {
    pub size: u64,
    pub mtime: i64,
    pub entry_count: usize,
}

pub fn pair_id(left: &str, right: &str) -> String {
    let mut h = crc32fast::Hasher::new();
    h.update(format!("{}|{}", left.replace('\\', "/").to_lowercase(), right.replace('\\', "/").to_lowercase()).as_bytes());
    format!("{:08x}", h.finalize())
}

pub fn sidecar_paths(left: &Path, right_zip: &Path) -> (PathBuf, PathBuf) {
    let main = PathBuf::from(format!("{}.szr_state.json", right_zip.to_string_lossy()));
    let mirror = left.join(".sync_zip_rust").join("state.json");
    (main, mirror)
}

fn read_one(p: &Path) -> Option<State> {
    let txt = fs::read_to_string(p).ok()?;
    let st: State = serde_json::from_str(&txt).ok()?;
    if st.schema != SCHEMA { return None; }
    Some(st)
}

pub fn load(left: &Path, right_zip: &Path) -> Option<State> {
    let (main, mirror) = sidecar_paths(left, right_zip);
    let a = read_one(&main);
    let b = read_one(&mirror);
    let pid = pair_id(&left.to_string_lossy(), &right_zip.to_string_lossy());
    let a = a.filter(|s| s.pair_id == pid);
    let b = b.filter(|s| s.pair_id == pid);
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.run_counter >= y.run_counter { x } else { y }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

pub fn new_state(left: &Path, right_zip: &Path) -> State {
    State { schema: SCHEMA.into(),
        pair_id: pair_id(&left.to_string_lossy(), &right_zip.to_string_lossy()),
        left_root: left.to_string_lossy().to_string(),
        right_zip: right_zip.to_string_lossy().to_string(),
        zip_identity: ZipIdentity::default(), run_counter: 0, last_sync: None,
        base: BTreeMap::new(), history: vec![], versions: vec![], last_compare: None }
}

pub fn save(left: &Path, right_zip: &Path, st: &State) -> std::io::Result<()> {
    let (main, mirror) = sidecar_paths(left, right_zip);
    let txt = serde_json::to_string_pretty(st).unwrap_or_default();
    if let Some(dir) = main.parent() { let _ = fs::create_dir_all(dir); }
    // keep .bak of previous state
    if main.exists() { let _ = fs::copy(&main, main.with_extension("json.bak")); }
    atomic_write(&main, txt.as_bytes())?;
    if let Some(dir) = mirror.parent() { let _ = fs::create_dir_all(dir); }
    atomic_write(&mirror, txt.as_bytes())?;
    Ok(())
}

pub fn version_dir(left: &Path, run_id: u64) -> PathBuf {
    left.join(".sync_zip_rust_versions").join(format!("run-{:04}", run_id))
}

pub fn version_path(left: &Path, run_id: u64, rel: &str) -> PathBuf {
    join_rel(&version_dir(left, run_id), rel)
}

/// `timestamp_file` naming: insert `YYYYMMDD_HHMMSS` before the file extension.
pub fn timestamp_file_name(rel: &str, ts_unix: i64) -> String {
    let (y, mo, d, h, mi, s) = crate::timeutil::unix_to_local(ts_unix);
    let stamp = format!("{:04}{:02}{:02}_{:02}{:02}{:02}", y, mo, d, h, mi, s);
    let (dir, name) = match rel.rfind('/') {
        Some(i) => (&rel[..i + 1], &rel[i + 1..]),
        None => ("", rel),
    };
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    format!("{}{}.{}{}", dir, stem, stamp, ext)
}

/// Version file path using timestamp_file naming under <left>/.sync_zip_rust_versions/run-NNNN/
pub fn version_ts_path(left: &Path, run_id: u64, rel: &str, ts_unix: i64) -> PathBuf {
    join_rel(&version_dir(left, run_id), &timestamp_file_name(rel, ts_unix))
}
