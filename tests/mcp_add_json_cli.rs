//! Real-binary acceptance tests for `cometix mcp add-json` against the official
//! 2.1.332 contract: validation messages, the stored config shape, the success
//! message, and `--client-secret`.

use serde_json::{Value, json};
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
        let root = std::env::temp_dir().join(format!("cometix-mcp-add-json-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        let cwd = root.join("work");
        fs::create_dir_all(home.join("plugins")).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        Self { root, home, cwd }
    }

    fn run(&self, args: &[&str], client_secret_env: Option<&str>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cometix"));
        command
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
            .stderr(Stdio::piped());
        if let Some(secret) = client_secret_env {
            command.env("MCP_CLIENT_SECRET", secret);
        }
        command.output().unwrap()
    }

    /// The server definitions stored for the local (project) scope.
    fn stored_local(&self) -> Value {
        let raw = fs::read(self.home.join(".claude.json")).unwrap();
        let value: Value = serde_json::from_slice(&raw).unwrap();
        value["projects"].as_object().unwrap().values().next().unwrap()["mcpServers"]
            .clone()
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
fn add_json_success_message_names_transport_and_stores_normalized_shape() {
    let f = Fixture::new();
    let out = f.run(&["mcp", "add-json", "s", r#"{"command":"cmd","bogus":1,"timeout":5000}"#], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "Added stdio MCP server s to local config");
    assert_eq!(
        f.stored_local()["s"],
        json!({"command":"cmd","args":[],"timeout":5000}),
        "args default, unknown keys dropped, timeout kept"
    );

    // `streamable-http` is stored as `http`; empty `oauth` objects are kept.
    let f2 = Fixture::new();
    let out = f2.run(&["mcp", "add-json", "r", r#"{"type":"streamable-http","url":"https://example.invalid/mcp","oauth":{}}"#], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "Added http MCP server r to local config");
    assert_eq!(
        f2.stored_local()["r"],
        json!({"type":"http","url":"https://example.invalid/mcp","oauth":{}})
    );
}

#[test]
fn add_json_validation_matches_official_messages() {
    let f = Fixture::new();
    let cases: [(&str, &str); 9] = [
        ("{}", "Invalid configuration: it needs a \"command\" for a local server, or a \"type\" and a \"url\" for a remote one."),
        (r#"{"url":"https://x.invalid"}"#, "Invalid configuration: it has a \"url\" but no \"type\". Add \"type\": \"http\" (or \"sse\" / \"ws\")."),
        (r#"{"type":"HTTP","url":"u"}"#, "Invalid configuration: unknown \"type\". Use \"stdio\", \"sse\", \"http\" (or \"streamable-http\") or \"ws\"."),
        (r#"{"type":"http"}"#, "Invalid configuration: url: expected string, received undefined"),
        (r#"{"command":123}"#, "Invalid configuration: command: expected string, received number"),
        (r#"{"command":"cmd","args":"x"}"#, "Invalid configuration: args: expected array, received string"),
        (r#"{"command":"cmd","env":"x"}"#, "Invalid configuration: env: expected record, received string"),
        (r#"{"command":"cmd","timeout":"x"}"#, "Invalid configuration: timeout: expected number, received string"),
        (r#"{"command":"cmd","timeout":0}"#, "Invalid configuration: timeout: Too small: expected number to be >0"),
    ];
    for (payload, expected) in cases {
        let out = f.run(&["mcp", "add-json", "s", payload], None);
        assert!(!out.status.success(), "{payload} should fail");
        assert_eq!(stderr(&out).trim(), expected, "payload={payload}");
    }
    // Nothing was written by the failed runs.
    assert!(!f.home.join(".claude.json").exists());
}

#[test]
fn add_json_lists_every_issue() {
    let f = Fixture::new();
    let out = f.run(&["mcp", "add-json", "s", r#"{"command":5,"args":[1,"a",2]}"#], None);
    assert!(!out.status.success());
    assert_eq!(
        stderr(&out).trim(),
        "Invalid configuration: command: expected string, received number, args.0: expected string, received number, args.2: expected string, received number"
    );
}

#[test]
fn add_json_client_secret_without_tty_or_env_fails_before_writing() {
    let f = Fixture::new();
    let payload = r#"{"type":"http","url":"https://example.invalid/mcp","oauth":{"clientId":"abc"}}"#;
    let out = f.run(&["mcp", "add-json", "s", payload, "--client-secret"], None);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stderr(&out).trim(),
        "No TTY available to prompt for client secret. Set MCP_CLIENT_SECRET env var instead."
    );
    assert_eq!(stdout(&out), "");
    assert!(!f.home.join(".claude.json").exists(), "server must not be written");
}

#[test]
fn add_json_client_secret_with_env_is_saved() {
    let f = Fixture::new();
    let payload = r#"{"type":"http","url":"https://example.invalid/mcp","oauth":{"clientId":"abc"}}"#;
    let out = f.run(&["mcp", "add-json", "s", payload, "--client-secret"], Some("s3cr3t"));
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "Added http MCP server s to local config");
    assert!(f.stored_local()["s"]["oauth"]["clientId"] == json!("abc"));
    assert!(f.home.join(".credentials.json").exists(), "secret is stored in the credentials file");

    // The flag is ignored (no error, no credentials) when no clientId is declared.
    let f2 = Fixture::new();
    let out = f2.run(&["mcp", "add-json", "s", r#"{"command":"cmd"}"#, "--client-secret"], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(!f2.home.join(".credentials.json").exists());
}

#[test]
fn add_client_secret_without_tty_fails_before_writing() {
    let f = Fixture::new();
    let out = f.run(
        &["mcp", "add", "--transport", "http", "s", "https://example.invalid/mcp", "--client-id", "abc", "--client-secret"],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stderr(&out).trim(),
        "No TTY available to prompt for client secret. Set MCP_CLIENT_SECRET env var instead."
    );
    assert!(!f.home.join(".claude.json").exists(), "server must not be written");
}
