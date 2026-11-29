//! Real-binary acceptance tests for `cometix plugin list`.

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
        let root = std::env::temp_dir().join(format!("cometix-plugin-list-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn write_installed(&self, plugins: Value) {
        let value = json!({ "version": 2, "plugins": plugins });
        fs::write(
            self.home.join("plugins").join("installed_plugins.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
    }

    fn write_settings(&self, enabled: Value) {
        fs::write(
            self.home.join("settings.json"),
            serde_json::to_vec_pretty(&json!({ "enabledPlugins": enabled })).unwrap(),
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

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn plugin_help_lists_management_commands() {
    let fixture = Fixture::new();
    let out = fixture.run(&["plugin", "--help"]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("Manage CometixCode plugins"));
    assert!(text.contains("list [options]                       List installed plugins"));
}

#[test]
fn plugin_list_empty_matches_official_copy() {
    let fixture = Fixture::new();
    let out = fixture.run(&["plugin", "list"]);
    assert!(out.status.success());
    assert_eq!(
        stdout(&out).trim(),
        "No plugins installed. Use `cometix plugin install` to install a plugin."
    );

    let json = fixture.run(&["plugin", "list", "--json"]);
    assert!(json.status.success());
    assert_eq!(stdout(&json).trim(), "[]");
}

#[test]
fn plugin_list_disabled_plugin_text_and_json() {
    let fixture = Fixture::new();
    fixture.write_installed(json!({
        "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
    }));
    let out = fixture.run(&["plugin", "list"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("Installed plugins:\n"));
    assert!(text.contains("  > demo@market\n"));
    assert!(text.contains("    Version: 1.0.0\n"));
    assert!(text.contains("    Scope: user\n"));
    assert!(text.contains("    Status: × disabled\n"));

    let json_out = fixture.run(&["plugin", "list", "--json"]);
    assert!(json_out.status.success());
    let value: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let arr = value.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], "demo@market");
    assert_eq!(arr[0]["version"], "1.0.0");
    assert_eq!(arr[0]["scope"], "user");
    assert_eq!(arr[0]["enabled"], false);
    assert_eq!(arr[0]["projectEnabled"], false);
    assert!(arr[0].get("installPath").is_some());
    assert!(arr[0].get("installedAt").is_some());
}

#[test]
fn plugin_list_enabled_plugin_missing_marketplace_fails_to_load() {
    let fixture = Fixture::new();
    fixture.write_installed(json!({
        "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
    }));
    fixture.write_settings(json!({ "demo@market": true }));
    let out = fixture.run(&["plugin", "list"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("    Status: × failed to load\n"), "text={text}");
    assert!(text.contains("    Error: Marketplace market not found\n"), "text={text}");
}

#[test]
fn plugin_list_rejects_unknown_option() {
    let fixture = Fixture::new();
    let out = fixture.run(&["plugin", "list", "--bogus"]);
    assert!(!out.status.success());
    assert_eq!(stderr(&out).trim(), "error: unknown option '--bogus'");
}

#[test]
fn plugin_list_help_exits_zero() {
    let fixture = Fixture::new();
    let out = fixture.run(&["plugin", "list", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix plugin list [options]"));
}


#[test]
fn plugin_list_data_size_only_with_json() {
    let f = Fixture::new();
    f.write_installed(json!({
        "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
    }));
    let sanitized: String = "demo@market"
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let data_dir = f.home.join("plugins").join("data").join(&sanitized);
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("blob.bin"), vec![0u8; 1002]).unwrap();

    let out = f.run(&["plugin", "list", "--json", "--data-size"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v[0]["dataDirSize"]["bytes"], 1002);
    assert!(v[0]["dataDirSize"]["human"].is_string());

    // Without --json the flag leaves the text listing unchanged.
    let text = f.run(&["plugin", "list", "--data-size"]);
    assert!(text.status.success());
    assert!(!stdout(&text).contains("dataDirSize"));
}

#[test]
fn plugin_list_available_envelope() {
    let f = Fixture::new();
    // A local directory marketplace that lists one plugin.
    let src = f.root.join("mkt-src");
    fs::create_dir_all(src.join(".claude-plugin")).unwrap();
    fs::write(
        src.join(".claude-plugin").join("marketplace.json"),
        serde_json::to_vec(&json!({
            "name": "mymkt",
            "owner": {"name": "me"},
            "plugins": [{"name": "foo", "source": "./foo", "description": "Foo plugin"}]
        }))
        .unwrap(),
    )
    .unwrap();
    let km = json!({
        "mymkt": {
            "source": {"source": "directory", "path": src.to_string_lossy()},
            "installLocation": src.to_string_lossy(),
            "lastUpdated": "2026-01-01T00:00:00.000Z"
        }
    });
    fs::write(
        f.home.join("plugins").join("known_marketplaces.json"),
        serde_json::to_vec_pretty(&km).unwrap(),
    )
    .unwrap();

    let out = f.run(&["plugin", "list", "--json", "--available"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["installed"].as_array().unwrap().is_empty());
    let a = v["available"].as_array().unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0]["pluginId"], "foo@mymkt");
    assert_eq!(a[0]["name"], "foo");
    assert_eq!(a[0]["marketplaceName"], "mymkt");
    assert_eq!(a[0]["source"], "./foo");

    // Without --available the JSON stays a bare array.
    let bare = f.run(&["plugin", "list", "--json"]);
    assert!(serde_json::from_slice::<Value>(&bare.stdout).unwrap().is_array());
}