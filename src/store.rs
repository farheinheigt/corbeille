use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::model::{IndexDb, IndexEntry};

pub struct Store {
    db: IndexDb,
}

impl Store {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self {
                db: IndexDb {
                    version: 1,
                    entries: Vec::new(),
                },
            });
        }

        let content = fs::read_to_string(path)
            .with_context(|| format!("Impossible de lire {}", path.display()))?;
        let mut db: IndexDb = serde_json::from_str(&content)
            .with_context(|| format!("JSON invalide dans {}", path.display()))?;
        if db.version == 0 {
            db.version = 1;
        }
        Ok(Self { db })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Impossible de creer le dossier {}", parent.display()))?;
        }
        let content = serde_json::to_string_pretty(&self.db)?;
        fs::write(path, content).with_context(|| format!("Impossible d'ecrire {}", path.display()))
    }

    pub fn upsert_entry(&mut self, entry: IndexEntry) {
        self.db.entries.retain(|e| e.trash_path != entry.trash_path);
        self.db.entries.push(entry);
    }

    pub fn remove_entry(&mut self, trash_path: &Path) {
        self.db.entries.retain(|e| e.trash_path != trash_path);
    }

    pub fn find_entry(&self, trash_path: &Path) -> Option<&IndexEntry> {
        self.db.entries.iter().find(|e| e.trash_path == trash_path)
    }

    pub fn remove_missing_entries(&mut self) {
        self.db.entries.retain(|e| e.trash_path.exists());
    }

    #[allow(dead_code)]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.db.entries
    }
}

pub fn default_store_path() -> Result<PathBuf> {
    let state_dir = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(dirs::state_dir)
        .or_else(|| dirs::home_dir().map(|h| h.join(".state")))
        .context("Impossible de resoudre le dossier d'etat (~/.state)")?;
    Ok(state_dir.join("corbeille").join("index.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use chrono::Utc;
    use tempfile::tempdir;

    #[test]
    fn load_save_roundtrip() {
        let tmp = tempdir().expect("tempdir");
        let file = tmp.path().join("index.json");

        let mut store = Store::load(&file).expect("load new");
        store.upsert_entry(IndexEntry {
            trash_path: tmp.path().join("a.txt"),
            original_path: PathBuf::from("/tmp/orig-a.txt"),
            deleted_at: Utc::now(),
        });
        store.save(&file).expect("save");

        let reloaded = Store::load(&file).expect("reload");
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(
            reloaded.entries()[0].original_path,
            PathBuf::from("/tmp/orig-a.txt")
        );
    }
}
