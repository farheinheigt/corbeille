use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use chrono::Utc;

use crate::model::{DeleteReport, IndexEntry, TrashItem};
use crate::store::Store;

const TRASH_BIN: &str = "/usr/bin/trash";
const PRIVACY_URL_FULL_DISK_ACCESS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
const PRIVACY_URL_SECURITY: &str = "x-apple.systempreferences:com.apple.preference.security";

fn home_dir() -> Result<PathBuf> {
    dirs::home_dir().context("Impossible de resoudre le home utilisateur")
}

fn trash_dir() -> Result<PathBuf> {
    if let Some(override_dir) = std::env::var_os("CORBEILLE_TRASH_DIR") {
        return Ok(PathBuf::from(override_dir));
    }
    Ok(home_dir()?.join(".Trash"))
}

fn trash_bin_path() -> PathBuf {
    std::env::var_os("CORBEILLE_TRASH_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(TRASH_BIN))
}

fn should_skip_finder_empty() -> bool {
    matches!(
        std::env::var("CORBEILLE_DISABLE_FINDER_EMPTY").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    )
}

fn is_permission_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(1)
}

fn open_privacy_settings() -> bool {
    for url in [PRIVACY_URL_FULL_DISK_ACCESS, PRIVACY_URL_SECURITY] {
        let status = Command::new("/usr/bin/open").arg(url).status();
        if matches!(status, Ok(s) if s.success()) {
            return true;
        }
    }
    false
}

fn permission_message(trash_path: &Path, opened_settings: bool) -> String {
    let mut message = format!(
        "Acces refuse a '{}'.\n\
         macOS bloque l'acces a la corbeille (~/.Trash) pour ce terminal.\n\
         Active 'Acces complet au disque' pour l'application terminal utilisee (Ghostty/Terminal/VS Code), puis relance-la entierement.\n\
         Note: macOS n'autorise pas un octroi automatique de ce droit par le binaire.",
        trash_path.display()
    );
    if opened_settings {
        message.push_str("\nReglages macOS ouverts automatiquement.");
    } else {
        message.push_str(
            "\nTu peux relancer avec '--open-settings' pour ouvrir les Reglages macOS automatiquement.",
        );
    }
    message
}

fn read_dir_with_permission_context(dir: &Path) -> Result<fs::ReadDir> {
    match fs::read_dir(dir) {
        Ok(entries) => Ok(entries),
        Err(err) if is_permission_error(&err) => {
            bail!("{}", permission_message(dir, false));
        }
        Err(err) => Err(err).with_context(|| format!("Lecture de {}", dir.display())),
    }
}

pub fn ensure_trash_access(open_settings: bool) -> Result<()> {
    let dir = trash_dir()?;
    if !dir.exists() {
        return Ok(());
    }
    match fs::read_dir(&dir) {
        Ok(_) => Ok(()),
        Err(err) if is_permission_error(&err) => {
            let opened = if open_settings {
                open_privacy_settings()
            } else {
                false
            };
            bail!("{}", permission_message(&dir, opened));
        }
        Err(err) => Err(err).with_context(|| format!("Lecture de {}", dir.display())),
    }
}

fn run_cmd(cmd: &mut Command, display_name: &str) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("Impossible d'executer '{display_name}'"))?;
    if status.success() {
        Ok(())
    } else {
        bail!("La commande '{display_name}' a echoue ({status}).");
    }
}

fn is_running_as_root() -> bool {
    match Command::new("/usr/bin/id").arg("-u").output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim() == "0",
        Err(_) => false,
    }
}

fn snapshot_trash_paths() -> Result<HashSet<PathBuf>> {
    let dir = trash_dir()?;
    if !dir.exists() {
        return Ok(HashSet::new());
    }
    let mut set = HashSet::new();
    for entry in read_dir_with_permission_context(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().map(|n| n == ".DS_Store").unwrap_or(false) {
            continue;
        }
        set.insert(path);
    }
    Ok(set)
}

fn pick_new_trash_path(
    before: &HashSet<PathBuf>,
    after: &HashSet<PathBuf>,
    source_name: &str,
) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = after.difference(before).cloned().collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|p| {
        let name_score = p
            .file_name()
            .map(|n| n.to_string_lossy().contains(source_name))
            .unwrap_or(false);
        let modified = fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        (name_score, modified)
    });
    candidates.pop()
}

fn abs_path(input: &Path) -> Result<PathBuf> {
    if input.is_absolute() {
        Ok(input.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(input))
    }
}

pub fn list_items(store: &Store) -> Result<Vec<TrashItem>> {
    let trash = trash_dir()?;
    if !trash.exists() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    for entry in read_dir_with_permission_context(&trash)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".DS_Store" {
            continue;
        }
        let idx = store.find_entry(&path);
        items.push(TrashItem {
            id: 0,
            name,
            trash_path: path,
            original_path: idx.map(|e| e.original_path.clone()),
            deleted_at: idx.map(|e| e.deleted_at),
            managed: idx.is_some(),
        });
    }

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for (i, item) in items.iter_mut().enumerate() {
        item.id = i + 1;
    }
    Ok(items)
}

pub fn delete_paths(paths: &[PathBuf], store: &mut Store) -> Result<DeleteReport> {
    if is_running_as_root() {
        bail!(
            "Mode sudo detecte. Pour eviter un comportement ambigu, execute 'corbeille delete' sans sudo.\n\
             Si tu dois supprimer en admin, utilise explicitement 'sudo rm ...' (sans routage vers corbeille)."
        );
    }

    let mut warnings = Vec::new();
    let mut deleted_count = 0usize;
    let mut managed_count = 0usize;

    for input in paths {
        let source = abs_path(input)?;
        if !source.exists() {
            warnings.push(format!("Ignore (absent): {}", source.display()));
            continue;
        }
        let source_name = source
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| source.display().to_string());

        let before = snapshot_trash_paths()?;
        let trash_bin = trash_bin_path();
        run_cmd(
            Command::new(&trash_bin).arg(&source),
            &trash_bin.display().to_string(),
        )?;
        deleted_count += 1;

        let mut detected = None;
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(70));
            let after = snapshot_trash_paths()?;
            detected = pick_new_trash_path(&before, &after, &source_name);
            if detected.is_some() {
                break;
            }
        }

        if let Some(trash_path) = detected {
            store.upsert_entry(IndexEntry {
                trash_path,
                original_path: source,
                deleted_at: Utc::now(),
            });
            managed_count += 1;
        } else {
            warnings.push(format!(
                "Suppression OK mais metadata origine introuvable pour '{}'.",
                source_name
            ));
        }
    }

    store.remove_missing_entries();
    Ok(DeleteReport {
        deleted_count,
        managed_count,
        warnings,
    })
}

fn remove_destination_if_needed(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
            .with_context(|| format!("Impossible de supprimer {}", path.display()))?;
    } else {
        fs::remove_file(path)
            .with_context(|| format!("Impossible de supprimer {}", path.display()))?;
    }
    Ok(())
}

pub fn empty_trash(store: &mut Store) -> Result<()> {
    let mut emptied_by_finder = false;
    if !should_skip_finder_empty() {
        let result = run_cmd(
            Command::new("/usr/bin/osascript")
                .arg("-e")
                .arg("tell application \"Finder\" to empty trash"),
            "osascript(empty trash)",
        );
        emptied_by_finder = result.is_ok();
    }
    if !emptied_by_finder {
        let trash = trash_dir()?;
        if trash.exists() {
            for entry in read_dir_with_permission_context(&trash)? {
                let entry = entry?;
                let path = entry.path();
                if path.file_name().map(|n| n == ".DS_Store").unwrap_or(false) {
                    continue;
                }
                remove_destination_if_needed(&path)?;
            }
        }
    }
    store.remove_missing_entries();
    Ok(())
}

pub fn delete_selected(
    trash_paths: &[PathBuf],
    store: &mut Store,
) -> Result<(usize, usize, Vec<String>)> {
    let mut deleted = 0usize;
    let mut skipped = 0usize;
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();

    for trash_path in trash_paths {
        if !seen.insert(trash_path.clone()) {
            continue;
        }
        if trash_path
            .file_name()
            .map(|n| n == ".DS_Store")
            .unwrap_or(false)
        {
            continue;
        }
        if !trash_path.exists() {
            skipped += 1;
            store.remove_entry(trash_path);
            warnings.push(format!("Element deja absent: {}", trash_path.display()));
            continue;
        }
        match remove_destination_if_needed(trash_path) {
            Ok(_) => {
                deleted += 1;
                store.remove_entry(trash_path);
            }
            Err(err) => {
                skipped += 1;
                warnings.push(format!(
                    "Suppression impossible '{}': {}",
                    trash_path.display(),
                    err
                ));
            }
        }
    }

    store.remove_missing_entries();
    Ok((deleted, skipped, warnings))
}
