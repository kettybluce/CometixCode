//! Real-binary acceptance tests for `cometix mcp add` (2.1.332): the success
//! message, stored config, and the `File modified` path for each scope.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
    cwd: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-mcp-add-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        let cwd = root.join("work");
        fs::create_dir_all(home.join("plugins")).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        Self { root, home, cwd }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cometix"))
            .args(args)
            .current_dir(&self.cwd)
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
fn add_stdio_local_message_and_stored_config() {
    let f = Fixture::new();
    let out = f.run(&["mcp", "add", "s", "cmd", "/c", "exit"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.starts_with("Added stdio MCP server s with command: cmd /c exit to local config\n"),
        "out={text}"
    );
    let raw: Value = serde_json::from_slice(&fs::read(f.home.join(".claude.json")).unwrap()).unwrap();
    let servers = &raw["projects"].as_object().unwrap().values().next().unwrap()["mcpServers"];
    assert_eq!(servers["s"]["command"], "cmd");
    assert_eq!(servers["s"]["args"][0], "/c");
}

#[test]
fn add_project_scope_prints_clean_mcp_json_path() {
    let f = Fixture::new();
    let out = f.run(&["mcp", "add", "-s", "project", "s", "cmd", "/c", "exit"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Added stdio MCP server s with command: cmd /c exit to project config"),
        "out={text}"
    );
    let modified = text.lines().find(|line| line.starts_with("File modified: ")).unwrap();
    assert!(modified.ends_with(".mcp.json"), "line={modified}");
    assert!(!modified.contains("//?/") && !modified.contains(r"\\?\"), "verbatim prefix leaked: {modified}");
    // `.mcp.json` lives in the working directory.
    let stored: Value = serde_json::from_slice(&fs::read(f.cwd.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(stored["mcpServers"]["s"]["command"], "cmd");
}

#[test]
fn add_redacts_sensitive_header() {
    let f = Fixture::new();
    let out = f.run(&["mcp", "add", "--transport", "http", "s", "https://x.invalid", "-H", "Authorization: Bearer abc"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("[REDACTED]"), "out={text}");
    assert!(!text.contains("Bearer abc"), "secret leaked: {text}");
}
