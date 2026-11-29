//! Real-binary acceptance tests for `cometix plugin configure` (no-options path).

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
        let root = std::env::temp_dir().join(format!("cometix-plugin-configure-{}", uuid::Uuid::new_v4()));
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
fn configure_no_options_human_and_json() {
    let f = Fixture::new();
    f.seed_and_install();

    let human = f.run(&["plugin", "configure", "foo@mymkt"]);
    assert!(human.status.success(), "stderr={}", stderr(&human));
    assert_eq!(stdout(&human).trim(), "foo (foo@mymkt) has no options to set.");

    let js = f.run(&["plugin", "configure", "foo@mymkt", "--json"]);
    assert!(js.status.success(), "stderr={}", stderr(&js));
    let v: Value = serde_json::from_slice(&js.stdout).unwrap();
    assert_eq!(v["pluginId"], "foo@mymkt");
    assert_eq!(v["displayName"], "foo");
    assert_eq!(v["schema"], json!({}));
    assert_eq!(v["inputs"], json!({}));
    assert_eq!(v["choices"], json!({}));
    assert_eq!(v["configured"], json!([]));
    assert_eq!(v["unconfigured"], json!([]));
}

#[test]
fn configure_errors() {
    let f = Fixture::new();
    f.seed_and_install();
    let missing = f.run(&["plugin", "configure", "nope@mymkt"]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("No installed plugin has the id \"nope@mymkt\""),
        "stderr={}",
        stderr(&missing)
    );

    let no_arg = f.run(&["plugin", "configure"]);
    assert!(!no_arg.status.success());
    assert_eq!(stderr(&no_arg).trim(), "error: missing required argument 'plugin'");
}
