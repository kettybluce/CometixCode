//! Real-binary acceptance tests for `cometix plugin details`.
//!
//! Empty-inventory output is byte-identical to the official CLI. When a plugin
//! has components, the component inventory and the per-component table match
//! exactly; only the "Always-on" total is an estimate (official labels token
//! counts as estimates too), so it is asserted structurally.

use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-plugin-details-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn seed(&self) {
        let src = self.root.join("mkt");
        fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("foo").join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("bar").join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("bar").join("skills").join("one")).unwrap();
        fs::create_dir_all(src.join("bar").join("agents")).unwrap();
        fs::write(
            src.join("foo").join(".claude-plugin").join("plugin.json"),
            serde_json::to_vec(&json!({"name":"foo","version":"1.0.0","description":"Foo plugin desc"})).unwrap(),
        )
        .unwrap();
        fs::write(
            src.join("bar").join(".claude-plugin").join("plugin.json"),
            serde_json::to_vec(&json!({"name":"bar","version":"1.0.0","description":"Bar"})).unwrap(),
        )
        .unwrap();
        fs::write(
            src.join("bar").join("skills").join("one").join("SKILL.md"),
            "# One\nThis skill does one thing. It has a few words to count tokens.",
        )
        .unwrap();
        fs::write(
            src.join("bar").join("agents").join("helper.md"),
            "# Helper agent\nYou are a helper. Do helpful things carefully.",
        )
        .unwrap();
        fs::write(
            src.join(".claude-plugin").join("marketplace.json"),
            serde_json::to_vec(&json!({
                "name": "mymkt",
                "owner": {"name": "me"},
                "plugins": [
                    {"name": "foo", "source": "./foo", "description": "Foo plugin desc"},
                    {"name": "bar", "source": "./bar", "description": "Bar"}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(self.run(&["plugin", "marketplace", "add", &src.to_string_lossy()]).status.success());
        assert!(self.run(&["plugin", "install", "foo@mymkt"]).status.success());
        assert!(self.run(&["plugin", "install", "bar@mymkt"]).status.success());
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
fn details_empty_inventory_is_exact() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "details", "foo@mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let expected = "foo 1.0.0\n  Description: Foo plugin desc\n  Source: foo@mymkt\n\nComponent inventory\n  Skills (0)\n  Agents (0)\n  Hooks (0)\n  MCP servers (0)\n  LSP servers (0)\n\nProjected token cost\n  Always-on:   ~0 tok   added to every session\n";
    assert_eq!(stdout(&out), expected);
}

#[test]
fn details_component_inventory_and_table() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "details", "bar@mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let t = stdout(&out);
    assert!(t.starts_with("bar 1.0.0\n  Description: Bar\n  Source: bar@mymkt\n"), "out={t}");
    assert!(t.contains("  Skills (1)  one"), "out={t}");
    assert!(t.contains("  Agents (1)  helper"), "out={t}");
    assert!(t.contains("Per-component (rounded)"), "out={t}");
    assert!(t.contains("  component  always-on  on-invoke"), "out={t}");
    assert!(t.contains("  one             < 20       < 20"), "out={t}");
    assert!(t.contains("  helper          < 20       < 20"), "out={t}");
    assert!(t.contains("On-invoke cost is paid each time a skill or agent fires."), "out={t}");
    assert!(t.contains("Token counts are estimates and may differ from actual usage."), "out={t}");
    // Always-on line is present (value is an estimate).
    assert!(t.lines().any(|l| l.starts_with("  Always-on:   ~") && l.ends_with("tok   added to every session")), "out={t}");
}

#[test]
fn details_not_installed() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "details", "nope@mymkt"]);
    assert!(!out.status.success());
    assert!(
        stdout(&out).contains("Plugin \"nope@mymkt\" not found. Run `cometix plugin list`"),
        "stdout={}",
        stdout(&out)
    );
    assert!(stderr(&out).is_empty(), "stderr={}", stderr(&out));
}
