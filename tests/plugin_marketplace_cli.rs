//! Real-binary acceptance tests for `cometix plugin marketplace list`.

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
        let root = std::env::temp_dir().join(format!("cometix-mkt-list-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn seed(&self) {
        let value = json!({
            "mymkt": {"source":{"source":"github","repo":"owner/repo"},"installLocation":"C:/cache/mymkt","lastUpdated":"2026-01-01T00:00:00.000Z"},
            "dirmkt": {"source":{"source":"directory","path":"C:/src/dirmkt"},"installLocation":"C:/src/dirmkt","lastUpdated":"2026-02-02T00:00:00.000Z"}
        });
        fs::write(
            self.home.join("plugins").join("known_marketplaces.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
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
fn marketplace_list_text_has_builtin_and_configured() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "marketplace", "list"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("Configured marketplaces:\n\n"));
    assert!(text.contains("  > anthropic-plugin-directory\n    Source: Built in (Anthropic Directory)\n"));
    assert!(text.contains("  > dirmkt\n    Source: Folder (C:/src/dirmkt)\n"));
    assert!(text.contains("  > mymkt\n    Source: GitHub (owner/repo)\n"));
}

#[test]
fn marketplace_list_json_lists_only_configured() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "marketplace", "list", "--json"]);
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let arr = v.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["name"], "dirmkt");
    assert_eq!(arr[0]["source"], "directory");
    assert_eq!(arr[0]["path"], "C:/src/dirmkt");
    assert_eq!(arr[1]["name"], "mymkt");
    assert_eq!(arr[1]["source"], "github");
    assert_eq!(arr[1]["repo"], "owner/repo");
}

#[test]
fn marketplace_list_empty() {
    let f = Fixture::new();
    let text = f.run(&["plugin", "marketplace", "list"]);
    assert!(text.status.success());
    assert!(stdout(&text).contains("anthropic-plugin-directory"));

    let json = f.run(&["plugin", "marketplace", "list", "--json"]);
    assert!(json.status.success());
    assert_eq!(stdout(&json).trim(), "[]");
}

#[test]
fn marketplace_help_exits_zero() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "marketplace", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix plugin marketplace [options] [command]"));
}

impl Fixture {
    fn known(&self) -> Value {
        serde_json::from_slice(
            &fs::read(self.home.join("plugins").join("known_marketplaces.json")).unwrap(),
        )
        .unwrap()
    }
    fn known_has(&self, name: &str) -> bool {
        self.known().get(name).is_some()
    }
}

#[test]
fn marketplace_remove_deletes_declaration() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "marketplace", "remove", "mymkt"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out), "√ Successfully removed marketplace: mymkt\n");
    assert!(!f.known_has("mymkt"));
    assert!(f.known_has("dirmkt"));
}

#[test]
fn marketplace_remove_json() {
    let f = Fixture::new();
    f.seed();
    let out = f.run(&["plugin", "marketplace", "rm", "dirmkt", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "marketplace-remove");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["marketplace"], "dirmkt");
    assert!(!f.known_has("dirmkt"));
}

#[test]
fn marketplace_remove_missing_and_no_arg_and_builtin() {
    let f = Fixture::new();
    f.seed();
    let missing = f.run(&["plugin", "marketplace", "remove", "nope"]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("× Failed to remove marketplace: Marketplace 'nope' not found"),
        "stderr={}",
        stderr(&missing)
    );

    let no_arg = f.run(&["plugin", "marketplace", "remove"]);
    assert!(!no_arg.status.success());
    assert_eq!(stderr(&no_arg).trim(), "error: missing required argument 'name'");

    let builtin = f.run(&["plugin", "marketplace", "remove", "anthropic-plugin-directory"]);
    assert!(builtin.status.success());
    assert!(stdout(&builtin).contains("Anthropic Directory is off."));
}

impl Fixture {
    fn add_src(&self, name: &str) -> PathBuf {
        let src = self.root.join(format!("src-{name}"));
        fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        fs::write(
            src.join(".claude-plugin").join("marketplace.json"),
            format!(r#"{{"name":"{name}","owner":{{"name":"me"}},"plugins":[]}}"#),
        )
        .unwrap();
        src
    }
    fn settings(&self) -> Value {
        serde_json::from_slice(&fs::read(self.home.join("settings.json")).unwrap()).unwrap()
    }
}

#[test]
fn marketplace_add_local_dir_records_and_declares() {
    let f = Fixture::new();
    let src = f.add_src("mymkt");
    let out = f.run(&["plugin", "marketplace", "add", &src.to_string_lossy()]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Adding marketplace…"), "out={text}");
    assert!(
        text.contains("√ Successfully added marketplace: mymkt (declared in user settings)"),
        "out={text}"
    );
    assert!(f.known_has("mymkt"));
    assert!(f.settings()["extraKnownMarketplaces"]["mymkt"].is_object());
}

#[test]
fn marketplace_add_json() {
    let f = Fixture::new();
    let src = f.add_src("mymkt");
    let out = f.run(&["plugin", "marketplace", "add", &src.to_string_lossy(), "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["command"], "marketplace-add");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["marketplace"], "mymkt");
    assert!(v["message"].as_str().unwrap().contains("declared in user settings"));
}

#[test]
fn marketplace_add_errors() {
    let f = Fixture::new();
    let missing = f.run(&["plugin", "marketplace", "add", "C:/definitely/not/here/xyz"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("× Path does not exist:"), "stderr={}", stderr(&missing));

    let bad = f.root.join("bad-src");
    fs::create_dir_all(bad.join(".claude-plugin")).unwrap();
    fs::write(bad.join(".claude-plugin").join("marketplace.json"), r#"{"name":"bad"}"#).unwrap();
    let invalid = f.run(&["plugin", "marketplace", "add", &bad.to_string_lossy()]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("× Failed to add marketplace:"),
        "stderr={}",
        stderr(&invalid)
    );

    let no_arg = f.run(&["plugin", "marketplace", "add"]);
    assert!(!no_arg.status.success());
    assert_eq!(stderr(&no_arg).trim(), "error: missing required argument 'source'");
}

#[test]
fn marketplace_update_all_and_one_and_json() {
    let f = Fixture::new();
    let s1 = f.add_src("m1");
    assert!(f.run(&["plugin", "marketplace", "add", &s1.to_string_lossy()]).status.success());
    let s2 = f.add_src("m2");
    assert!(f.run(&["plugin", "marketplace", "add", &s2.to_string_lossy()]).status.success());

    let all = f.run(&["plugin", "marketplace", "update"]);
    assert!(all.status.success(), "stderr={}", stderr(&all));
    let t = stdout(&all);
    assert!(t.starts_with("Updating marketplaces..."), "out={t}");
    assert!(t.contains("Anthropic Directory (built in) could not be refreshed and was skipped"));
    assert!(t.contains("√ Successfully updated 2 marketplaces"), "out={t}");

    let one = f.run(&["plugin", "marketplace", "update", "m1"]);
    assert!(one.status.success(), "stderr={}", stderr(&one));
    let t = stdout(&one);
    assert!(t.contains("Updating marketplace: m1..."), "out={t}");
    assert!(t.contains("Validating local marketplace"));
    assert!(t.contains("√ Successfully updated marketplace: m1"));

    let js = f.run(&["plugin", "marketplace", "update", "m1", "--json"]);
    assert!(js.status.success(), "stderr={}", stderr(&js));
    let v: Value = serde_json::from_slice(&js.stdout).unwrap();
    assert_eq!(v["command"], "marketplace-update");
    assert_eq!(v["outcome"], "ok");
    assert_eq!(v["marketplace"], "m1");
    let msg = v["message"].as_str().unwrap();
    assert!(msg.contains("Validating local marketplace"), "msg={msg}");
    assert!(msg.contains("Successfully updated marketplace: m1"));
}

#[test]
fn marketplace_update_missing_and_json_without_name() {
    let f = Fixture::new();
    let missing = f.run(&["plugin", "marketplace", "update", "nope"]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("× Failed to update marketplace(s): Marketplace 'nope' not found. Available marketplaces:"),
        "stderr={}",
        stderr(&missing)
    );

    let json_no_name = f.run(&["plugin", "marketplace", "update", "--json"]);
    assert!(!json_no_name.status.success());
    assert!(
        stderr(&json_no_name).contains("--json needs a marketplace name"),
        "stderr={}",
        stderr(&json_no_name)
    );
}
