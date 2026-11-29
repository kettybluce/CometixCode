//! Real-binary acceptance tests for `cometix plugin prune|autoremove`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-plugin-prune-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cometix"))
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_TELEMETRY", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn prune_reports_nothing_at_user_scope() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "prune"]);
    assert!(out.status.success());
    assert_eq!(
        stdout(&out),
        "Nothing to prune (no auto-installed plugins at user scope).\n"
    );
}

#[test]
fn prune_dry_run_and_scope() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "prune", "--dry-run"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("Nothing to prune"));

    let proj = f.run(&["plugin", "autoremove", "-s", "project"]);
    assert!(proj.status.success());
    assert_eq!(
        stdout(&proj),
        "Nothing to prune (no auto-installed plugins at project scope).\n"
    );
}

#[test]
fn prune_rejects_unknown_option_and_invalid_scope() {
    let f = Fixture::new();
    let json = f.run(&["plugin", "prune", "--json"]);
    assert!(!json.status.success());
    assert_eq!(stderr(&json).trim(), "error: unknown option '--json'");

    let bad = f.run(&["plugin", "prune", "-s", "enterprise"]);
    assert!(!bad.status.success());
    assert!(stderr(&bad).to_lowercase().contains("scope"), "stderr={}", stderr(&bad));
}

#[test]
fn prune_help_exits_zero() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "prune", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix plugin prune|autoremove [options]"));
}
