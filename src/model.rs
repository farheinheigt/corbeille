use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexEntry {
    pub trash_path: PathBuf,
    pub original_path: PathBuf,
    pub deleted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IndexDb {
    pub version: u32,
    pub entries: Vec<IndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: usize,
    pub name: String,
    pub trash_path: PathBuf,
    pub original_path: Option<PathBuf>,
    pub deleted_at: Option<DateTime<Utc>>,
    pub managed: bool,
}

#[derive(Debug, Clone)]
pub struct DeleteReport {
    pub deleted_count: usize,
    pub managed_count: usize,
    pub warnings: Vec<String>,
}
