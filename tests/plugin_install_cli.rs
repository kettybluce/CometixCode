//! Real-binary acceptance tests for `cometix plugin install` from a local marketplace.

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
        let root = std::env::temp_dir().join(format!("cometix-plugin-install-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    /// Creates a local directory marketplace (`mymkt`) containing plugin `foo`.
    fn seed_marketplace(&self) {
        let src = self.root.join("mkt");
        fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("foo").join(".claude-plugin")).unwrap();
        fs::write(
            src.join("foo").join(".claude-plugin").join("plugin.json"),
            serde_json::to_vec(&json!({"name":"foo","version":"1.0.0","description":"Foo plugin"})).unwrap(),
        )
        .unwrap();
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
        let out = self.run(&["plugin", "marketplace", "add", &src.to_string_lossy()]);
        assert!(out.status.success(), "add stderr={}", stderr(&out));
    }

    fn installed_ids(&self) -> Vec<String> {
        let path = self.home.join("plugins").join("installed_plugins.json");
        let Ok(raw) = fs::read(&path) else { return Vec::new() };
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
fn install_from_local_marketplace() {
    let f = Fixture::new();
    f.seed_marketplace();
    let out = f.run(&["plugin", "install", "foo@mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Installing plugin \"foo@mymkt\"..."), "out={text}");
    assert!(
        text.contains("√ Successfully installed plugin: foo@mymkt (scope: user)"),
        "out={text}"
    );
    assert!(f.installed_ids().contains(&"foo@mymkt".to_string()));
}

#[test]
fn install_already_installed_message_and_json() {
    let f = Fixture::new();
    f.seed_marketplace();
    assert!(f.run(&["plugin", "install", "foo@mymkt"]).status.success());

    let again = f.run(&["plugin", "install", "foo@mymkt"]);
    assert!(again.status.success(), "stderr={}", stderr(&again));
    let text = stdout(&again);
    assert!(text.contains("is already installed (scope: user)"), "out={text}");
    assert!(text.contains("loads in place from"), "out={text}");

    let js = f.run(&["plugin", "install", "foo@mymkt", "--json"]);
    assert!(js.status.success(), "stderr={}", stderr(&js));
    let v: Value = serde_json::from_slice(&js.stdout).unwrap();
    assert_eq!(v["command"], "install");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["plugin"], "foo@mymkt");
    assert_eq!(v["scope"], "user");
    assert_eq!(v["installedVersion"], "1.0.0");
    assert_eq!(v["availableVersion"], "1.0.0");
}

#[test]
fn install_json_first_has_no_version_fields() {
    let f = Fixture::new();
    f.seed_marketplace();
    let out = f.run(&["plugin", "install", "foo@mymkt", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "install");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["plugin"], "foo@mymkt");
    assert_eq!(v["pluginId"], "foo@mymkt");
    assert_eq!(v["message"], "Successfully installed plugin: foo@mymkt (scope: user)");
    assert!(v.get("installedVersion").is_none());
}

#[test]
fn install_missing_and_no_arg() {
    let f = Fixture::new();
    f.seed_marketplace();
    let missing = f.run(&["plugin", "install", "nope@mymkt"]);
    assert!(!missing.status.success());
    let e = stderr(&missing);
    assert!(e.contains("× Failed to install plugin \"nope@mymkt\":"), "stderr={e}");
    assert!(e.contains("Your local copy may be out of date"), "stderr={e}");

    let no_arg = f.run(&["plugin", "install"]);
    assert!(!no_arg.status.success());
    assert_eq!(stderr(&no_arg).trim(), "error: missing required argument 'plugin'");
}

#[test]
fn install_pulls_manifest_dependencies() {
    let f = Fixture::new();
    let src = f.root.join("depmkt");
    fs::create_dir_all(src.join(".claude-plugin")).unwrap();
    fs::create_dir_all(src.join("parent").join(".claude-plugin")).unwrap();
    fs::create_dir_all(src.join("child").join(".claude-plugin")).unwrap();
    fs::write(
        src.join("parent").join(".claude-plugin").join("plugin.json"),
        serde_json::to_vec(&json!({"name":"parent","version":"1.0.0","description":"Parent","dependencies":["child"]})).unwrap(),
    )
    .unwrap();
    fs::write(
        src.join("child").join(".claude-plugin").join("plugin.json"),
        serde_json::to_vec(&json!({"name":"child","version":"1.0.0","description":"Child"})).unwrap(),
    )
    .unwrap();
    fs::write(
        src.join(".claude-plugin").join("marketplace.json"),
        serde_json::to_vec(&json!({
            "name": "dm",
            "owner": {"name": "me"},
            "plugins": [
                {"name": "parent", "source": "./parent", "description": "Parent"},
                {"name": "child", "source": "./child", "description": "Child"}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(f.run(&["plugin", "marketplace", "add", &src.to_string_lossy()]).status.success());

    let out = f.run(&["plugin", "install", "parent@dm"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(
        stdout(&out).contains("√ Successfully installed plugin: parent@dm (scope: user) (+ 1 dependency: child)"),
        "out={}",
        stdout(&out)
    );
    // The dependency is installed alongside the parent.
    let ids = f.installed_ids();
    assert!(ids.contains(&"parent@dm".to_string()), "ids={ids:?}");
    assert!(ids.contains(&"child@dm".to_string()), "ids={ids:?}");

    // A still-required plugin cannot be disabled on its own.
    let disabled = f.run(&["plugin", "disable", "child@dm"]);
    assert!(!disabled.status.success());
    let e = stderr(&disabled);
    assert!(e.contains("child is still required by parent"), "stderr={e}");
    assert!(e.contains("cometix plugin disable parent@dm && cometix plugin disable child@dm"), "stderr={e}");

    // Uninstalling a plugin that another enabled plugin depends on succeeds but
    // warns who still requires it.
    let child = f.run(&["plugin", "uninstall", "child@dm"]);
    assert!(child.status.success(), "stderr={}", stderr(&child));
    assert!(
        stdout(&child).contains("√ Successfully uninstalled plugin: child (scope: user) — warning: required by parent"),
        "out={}",
        stdout(&child)
    );

    // After removing the parent, prune cleans up the orphaned dependency.
    assert!(f.run(&["plugin", "uninstall", "parent@dm"]).status.success());
    assert!(f.run(&["plugin", "prune"]).status.success());
    assert!(!f.installed_ids().contains(&"child@dm".to_string()));
}
