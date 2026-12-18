use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SyncVariant { TwoWay, Mirror, Update, Custom }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CompareVariant { TimeSize, Content, Size }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy { Skip, PreferLeft, PreferRight, KeepBoth }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FilterSettings {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl Default for FilterSettings {
    fn default() -> Self {
        FilterSettings {
            include: vec![],
            // PRD §4.3 default excludes
            exclude: vec!["*.tmp".into(), "~$*".into(), ".DS_Store".into(), "Thumbs.db".into(), "desktop.ini".into()],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZipSettings {
    /// "auto" | "store" | "deflate"
    pub compression: String,
    pub level: Option<i32>,
    /// Optimize zip layout for the target drive (USB -> store/fast + 4K alignment).
    pub usb_optimize: bool,
    pub keep_empty_dirs: bool,
    pub write_zip_backup: bool,
}

impl Default for ZipSettings {
    fn default() -> Self {
        ZipSettings { compression: "auto".into(), level: None, usb_optimize: true,
            keep_empty_dirs: false, write_zip_backup: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairSettings {
    pub sync_variant: SyncVariant,
    pub compare_variant: CompareVariant,
    pub conflict_policy: ConflictPolicy,
    pub time_tolerance_secs: i64,
    pub filter: FilterSettings,
    pub zip: ZipSettings,
    /// Keep deleted/overwritten files under <left>/.sync_zip_rust_versions/<run_id>/
    pub versioning: bool,
}

impl Default for PairSettings {
    fn default() -> Self {
        PairSettings { sync_variant: SyncVariant::TwoWay, compare_variant: CompareVariant::TimeSize,
            conflict_policy: ConflictPolicy::Skip, time_tolerance_secs: 2,
            filter: FilterSettings::default(), zip: ZipSettings::default(), versioning: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareRequest {
    pub left: String,
    pub right: String,
    #[serde(default)]
    pub settings: PairSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncRequest {
    pub left: String,
    pub right: String,
    #[serde(default)]
    pub settings: PairSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Equal, OnlyLeft, OnlyRight, LeftNewer, RightNewer, Conflict, MovedLeftToRight, MovedRightToLeft, TypeMismatch,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    None, CopyL2R, CopyR2L, DeleteLeft, DeleteRight, RenameL2R, RenameR2L, Conflict, MkDirLeft, MkDirRight,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareRow {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub left_size: Option<u64>,
    pub left_mtime: Option<i64>,
    pub right_size: Option<u64>,
    pub right_mtime: Option<i64>,
    pub right_crc: Option<u32>,
    pub right_compressed: Option<u64>,
    pub category: Category,
    pub action: Action,
    pub note: String,
    /// For rename/move rows: the destination relative path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct CompareSummary {
    pub total: usize,
    pub equal: usize,
    pub only_left: usize,
    pub only_right: usize,
    pub left_newer: usize,
    pub right_newer: usize,
    pub conflict: usize,
    pub moves: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareResponse {
    pub left: String,
    pub right: String,
    pub rows: Vec<CompareRow>,
    pub summary: CompareSummary,
    pub left_entries: usize,
    pub right_entries: usize,
    pub zip_size: u64,
    pub index_hits: usize,
    pub index_misses: usize,
    pub elapsed_ms: u128,
    pub state_found: bool,
    pub drive_hint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncSummary {
    pub run_id: u64,
    pub copied_l2r: usize,
    pub copied_r2l: usize,
    pub deleted_left: usize,
    pub deleted_right: usize,
    pub renamed: usize,
    pub conflicts_skipped: usize,
    pub versioned: usize,
    pub bytes_written: u64,
    pub zip_rebuilt: bool,
    pub created_zip: bool,
    pub zip_size_before: u64,
    pub zip_size_after: u64,
    pub elapsed_ms: u128,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriveInfo {
    pub letter: String,
    pub root: String,
    pub drive_type: String,
    pub removable: bool,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}
