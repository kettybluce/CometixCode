//! Real-binary acceptance tests for the `cometix agents` shell (no-session case).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-agents-{}", uuid::Uuid::new_v4()));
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
fn agents_json_empty_matches_official() {
    let f = Fixture::new();
    let out = f.run(&["agents", "--json"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "[]");

    let all = f.run(&["agents", "--json", "--all", "--cwd", "/tmp/x"]);
    assert!(all.status.success(), "stderr={}", stderr(&all));
    assert_eq!(stdout(&all).trim(), "[]");
}

#[test]
fn agents_text_requires_tty() {
    let f = Fixture::new();
    let out = f.run(&["agents"]);
    assert!(!out.status.success());
    let e = stderr(&out);
    assert!(e.contains("requires an interactive terminal"), "stderr={e}");
    assert!(e.contains("cometix agents --json"), "stderr={e}");
}

#[test]
fn agents_help() {
    let f = Fixture::new();
    let out = f.run(&["agents", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix agents [options]"));
}
