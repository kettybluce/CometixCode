//! Real-binary acceptance tests for `cometix plugin update` (local marketplace).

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
        let root = std::env::temp_dir().join(format!("cometix-plugin-update-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn seed_and_install(&self) {
        let src = self.root.join("mkt");
        fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("foo").join(".claude-plugin")).unwrap();
        fs::write(
            src.join("foo").join(".claude-plugin").join("plugin.json"),
            serde_json::to_vec(&json!({"name":"foo","version":"1.0.0","description":"Foo"})).unwrap(),
        )
        .unwrap();
        fs::write(
            src.join(".claude-plugin").join("marketplace.json"),
            serde_json::to_vec(&json!({
                "name": "mymkt",
                "owner": {"name": "me"},
                "plugins": [{"name": "foo", "source": "./foo", "description": "Foo"}]
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(self.run(&["plugin", "marketplace", "add", &src.to_string_lossy()]).status.success());
        assert!(self.run(&["plugin", "install", "foo@mymkt"]).status.success());
    }

    /// Rewrite the source marketplace plugin's version (to exercise a real bump).
    fn set_source_version(&self, version: &str) {
        let path = self
            .root
            .join("mkt")
            .join("foo")
            .join(".claude-plugin")
            .join("plugin.json");
        fs::write(
            path,
            serde_json::to_vec(&json!({"name":"foo","version":version,"description":"Foo"})).unwrap(),
        )
        .unwrap();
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
fn update_up_to_date_human() {
    let f = Fixture::new();
    f.seed_and_install();
    let out = f.run(&["plugin", "update", "foo@mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let t = stdout(&out);
    assert!(t.contains("Checking for updates for plugin \"foo@mymkt\"…"), "out={t}");
    assert!(t.contains("foo is read from its folder,"), "out={t}");
    assert!(t.contains("nothing to update."), "out={t}");
    assert!(t.contains("√ foo is already at the latest version (1.0.0)."), "out={t}");
}

#[test]
fn update_up_to_date_json() {
    let f = Fixture::new();
    f.seed_and_install();
    let out = f.run(&["plugin", "update", "foo@mymkt", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "update");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["plugin"], "foo@mymkt");
    assert_eq!(v["updateOutcome"], "up_to_date");
    assert_eq!(v["oldVersion"], "1.0.0");
    assert_eq!(v["newVersion"], "1.0.0");
    assert_eq!(v["message"], "foo is already at the latest version (1.0.0).");
    // Progress lines are suppressed in --json.
    assert!(stdout(&out).trim_start().starts_with('{'));
}

#[test]
fn update_missing_and_no_arg() {
    let f = Fixture::new();
    f.seed_and_install();
    let missing = f.run(&["plugin", "update", "bar@mymkt"]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("× Failed to update plugin \"bar@mymkt\": Plugin \"bar\" not found"),
        "stderr={}",
        stderr(&missing)
    );

    let no_arg = f.run(&["plugin", "update"]);
    assert!(!no_arg.status.success());
    assert_eq!(stderr(&no_arg).trim(), "error: missing required argument 'plugin'");
}

#[test]
fn update_to_newer_version_installs_it() {
    let f = Fixture::new();
    f.seed_and_install();
    f.set_source_version("1.1.0");
    let out = f.run(&["plugin", "update", "foo@mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("√ Plugin \"foo\" updated from 1.0.0 to 1.1.0 for scope user. Restart to apply changes."),
        "out={text}"
    );
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(f.home.join("plugins").join("installed_plugins.json")).unwrap()).unwrap();
    assert_eq!(raw["plugins"]["foo@mymkt"][0]["version"], "1.1.0");
}

