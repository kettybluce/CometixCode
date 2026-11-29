//! Real-binary acceptance tests for `cometix plugin uninstall`.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-plugin-uninstall-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    /// Seeds an installed plugin (user scope) with a real install directory.
    fn seed_demo(&self) {
        let inst = self.root.join("cache").join("demo");
        fs::create_dir_all(inst.join(".claude-plugin")).unwrap();
        fs::write(
            inst.join(".claude-plugin").join("plugin.json"),
            serde_json::to_vec(&json!({"name":"demo","description":"d"})).unwrap(),
        )
        .unwrap();
        let value = json!({
            "version": 2,
            "plugins": {
                "demo@market": [{ "scope": "user", "installPath": inst.to_string_lossy(), "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
            }
        });
        fs::write(
            self.home.join("plugins").join("installed_plugins.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
        fs::write(
            self.home.join("settings.json"),
            serde_json::to_vec_pretty(&json!({"enabledPlugins":{"demo@market": true}})).unwrap(),
        )
        .unwrap();
    }

    fn installed_ids(&self) -> Vec<String> {
        let raw = fs::read(self.home.join("plugins").join("installed_plugins.json")).unwrap();
        let v: Value = serde_json::from_slice(&raw).unwrap();
        v.get("plugins")
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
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
fn uninstall_success_human_and_removes_installation() {
    let f = Fixture::new();
    f.seed_demo();
    let out = f.run(&["plugin", "uninstall", "demo@market"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out), "√ Successfully uninstalled plugin: demo (scope: user)\n");
    assert!(!f.installed_ids().contains(&"demo@market".to_string()));
}

#[test]
fn uninstall_json_reports_kept_data() {
    let f = Fixture::new();
    f.seed_demo();
    let out = f.run(&["plugin", "uninstall", "demo@market", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "uninstall");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["plugin"], "demo@market");
    assert_eq!(v["scope"], "user");
    assert_eq!(v["keptData"], false);
}

#[test]
fn uninstall_keep_data_sets_kept_data_true() {
    let f = Fixture::new();
    f.seed_demo();
    let out = f.run(&["plugin", "uninstall", "demo@market", "--keep-data", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["keptData"], true);
}

#[test]
fn uninstall_missing_plugin_and_not_found() {
    let f = Fixture::new();
    f.seed_demo();
    let none = f.run(&["plugin", "uninstall"]);
    assert!(!none.status.success());
    assert_eq!(stderr(&none).trim(), "error: missing required argument 'plugin'");

    let nf = f.run(&["plugin", "uninstall", "nope@x"]);
    assert!(!nf.status.success());
    assert!(
        stderr(&nf).contains("× Failed to uninstall plugin \"nope@x\":"),
        "stderr={}",
        stderr(&nf)
    );
}

#[test]
fn uninstall_prune_appends_empty_prune_line() {
    let f = Fixture::new();
    f.seed_demo();
    let out = f.run(&["plugin", "uninstall", "demo@market", "--prune"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(stdout(&out).contains("Successfully uninstalled plugin: demo"));
    assert!(stdout(&out).contains("Nothing to prune"));
}
