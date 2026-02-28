use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

struct TestCtx {
    _temp: TempDir,
    workspace: PathBuf,
    trash_dir: PathBuf,
    state_home: PathBuf,
    fake_trash_bin: PathBuf,
}

impl TestCtx {
    fn new() -> Self {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path().to_path_buf();
        let workspace = root.join("workspace");
        let trash_dir = root.join("trash");
        let state_home = root.join("state");
        let fake_trash_bin = root.join("fake-trash.sh");

        fs::create_dir_all(&workspace).expect("workspace");
        fs::create_dir_all(&trash_dir).expect("trash_dir");
        fs::create_dir_all(&state_home).expect("state_home");

        let script = r#"#!/bin/sh
set -eu
dest="${CORBEILLE_TRASH_DIR:?CORBEILLE_TRASH_DIR missing}"
mkdir -p "$dest"
for src in "$@"; do
  base="$(basename "$src")"
  target="$dest/$base"
  i=1
  while [ -e "$target" ]; do
    target="$dest/$base $i"
    i=$((i+1))
  done
  /bin/mv "$src" "$target"
done
"#;
        fs::write(&fake_trash_bin, script).expect("write fake trash");
        let mut perms = fs::metadata(&fake_trash_bin).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_trash_bin, perms).expect("chmod");

        Self {
            _temp: temp,
            workspace,
            trash_dir,
            state_home,
            fake_trash_bin,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_corbeille"));
        cmd.current_dir(&self.workspace)
            .env("CORBEILLE_TRASH_DIR", &self.trash_dir)
            .env("CORBEILLE_TRASH_BIN", &self.fake_trash_bin)
            .env("CORBEILLE_DISABLE_FINDER_EMPTY", "1")
            .env("XDG_STATE_HOME", &self.state_home);
        cmd
    }

    fn run_ok(&self, args: &[&str]) -> String {
        let assert = self.command().args(args).assert().success();
        String::from_utf8(assert.get_output().stdout.clone()).expect("stdout utf8")
    }

    fn run_ok_silent(&self, args: &[&str]) {
        self.command().args(args).assert().success();
    }
}

fn list_json(ctx: &TestCtx) -> Vec<Value> {
    let out = ctx.run_ok(&["list", "--json"]);
    let value: Value = serde_json::from_str(&out).expect("json");
    value.as_array().cloned().expect("json array")
}

fn count_trash_entries(dir: &Path) -> usize {
    fs::read_dir(dir)
        .expect("read_dir")
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy() != ".DS_Store")
        .count()
}

#[test]
fn e2e_delete_and_list() {
    let ctx = TestCtx::new();
    fs::write(ctx.workspace.join("a.txt"), "alpha").expect("write a.txt");

    ctx.run_ok_silent(&["delete", "a.txt"]);
    assert!(!ctx.workspace.join("a.txt").exists());

    let items = list_json(&ctx);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["name"], "a.txt");
    assert_eq!(items[0]["managed"], true);
}

#[test]
fn e2e_purge_trash() {
    let ctx = TestCtx::new();
    fs::write(ctx.workspace.join("c.txt"), "charlie").expect("c");
    fs::write(ctx.workspace.join("d.txt"), "delta").expect("d");

    ctx.run_ok_silent(&["delete", "c.txt", "d.txt"]);
    assert_eq!(count_trash_entries(&ctx.trash_dir), 2);

    ctx.run_ok_silent(&["purge", "--yes"]);
    assert_eq!(count_trash_entries(&ctx.trash_dir), 0);
    assert!(list_json(&ctx).is_empty());
}
