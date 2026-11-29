//! Real-binary acceptance tests for `cometix plugin enable|disable`.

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
        let root = std::env::temp_dir().join(format!("cometix-plugin-toggle-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn seed_installed(&self, entries: Value) {
        let value = json!({ "version": 2, "plugins": entries });
        fs::write(
            self.home.join("plugins").join("installed_plugins.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
    }

    fn seed_settings(&self, enabled: Value) {
        fs::write(
            self.home.join("settings.json"),
            serde_json::to_vec_pretty(&json!({ "enabledPlugins": enabled })).unwrap(),
        )
        .unwrap();
    }

    fn settings(&self) -> Value {
        serde_json::from_slice(&fs::read(self.home.join("settings.json")).unwrap()).unwrap()
    }

    fn enabled_value(&self, id: &str) -> Option<bool> {
        self.settings()
            .get("enabledPlugins")
            .and_then(|v| v.get(id))
            .and_then(Value::as_bool)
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

fn demo() -> Value {
    json!({ "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }] })
}

#[test]
fn enable_then_already_enabled() {
    let f = Fixture::new();
    f.seed_installed(demo());

    let out = f.run(&["plugin", "enable", "demo@market"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out), "√ Successfully enabled plugin: demo (scope: user)\n");
    assert_eq!(f.enabled_value("demo@market"), Some(true));

    let again = f.run(&["plugin", "enable", "demo@market"]);
    assert!(!again.status.success());
    assert!(stderr(&again).contains("× Failed to enable plugin \"demo@market\": Plugin \"demo@market\" is already enabled"));
}

#[test]
fn disable_then_already_disabled() {
    let f = Fixture::new();
    f.seed_installed(demo());
    f.seed_settings(json!({ "demo@market": true }));

    let out = f.run(&["plugin", "disable", "demo@market"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out), "√ Successfully disabled plugin: demo (scope: user)\n");
    assert_eq!(f.enabled_value("demo@market"), Some(false));

    let again = f.run(&["plugin", "disable", "demo@market"]);
    assert!(!again.status.success());
    assert!(stderr(&again).contains("is already disabled"));
}

#[test]
fn enable_json_ok_and_already_failed() {
    let f = Fixture::new();
    f.seed_installed(demo());

    let out = f.run(&["plugin", "enable", "demo@market", "--json"]);
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "enable");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["plugin"], "demo@market");
    assert_eq!(v["pluginId"], "demo@market");
    assert_eq!(v["scope"], "user");

    let again = f.run(&["plugin", "enable", "demo@market", "--json"]);
    assert!(!again.status.success());
    let v: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(v["outcome"], "failed");
    assert_eq!(v["failureCode"], "already_in_goal_state");
    assert_eq!(v["alreadyInGoalState"], true);
    assert!(stderr(&again).contains("× Failed to enable plugin"));
}

#[test]
fn enable_unknown_plugin_still_enables() {
    let f = Fixture::new();
    f.seed_installed(json!({}));
    let out = f.run(&["plugin", "enable", "nope@x"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(f.enabled_value("nope@x"), Some(true));
}

#[test]
fn missing_argument_errors() {
    let f = Fixture::new();
    f.seed_installed(demo());

    let enable = f.run(&["plugin", "enable"]);
    assert!(!enable.status.success());
    assert_eq!(stderr(&enable).trim(), "error: missing required argument 'plugin'");

    let disable = f.run(&["plugin", "disable"]);
    assert!(!disable.status.success());
    assert_eq!(
        stderr(&disable).trim(),
        "Please specify a plugin name or use --all to disable all plugins"
    );
}

#[test]
fn help_exits_zero() {
    let f = Fixture::new();
    let e = f.run(&["plugin", "enable", "--help"]);
    assert!(e.status.success());
    assert!(stdout(&e).starts_with("Usage: cometix plugin enable [options] <plugin>"));
    let d = f.run(&["plugin", "disable", "--help"]);
    assert!(d.status.success());
    assert!(stdout(&d).starts_with("Usage: cometix plugin disable [options] [plugin]"));
}

#[test]
fn disable_all_reports_and_clears() {
    let f = Fixture::new();
    f.seed_installed(json!({
        "a@m": [{ "scope": "user", "installPath": "C:/c/a", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }],
        "b@m": [{ "scope": "user", "installPath": "C:/c/b", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
    }));
    f.seed_settings(json!({ "a@m": true, "b@m": true }));

    let out = f.run(&["plugin", "disable", "--all"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(stdout(&out).starts_with("√ Disabled "), "out={}", stdout(&out));

    let json_out = {
        f.seed_settings(json!({ "a@m": true, "b@m": true }));
        f.run(&["plugin", "disable", "--all", "--json"])
    };
    assert!(json_out.status.success());
    let v: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(v["command"], "disable");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["all"], true);
    assert!(v["message"].as_str().unwrap().starts_with("Disabled "));
}
