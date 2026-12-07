//! Real-binary acceptance tests for `cometix plugin validate` (fresh-plugin case).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-validate-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn plugin(&self, manifest: &str) -> PathBuf {
        let dir = self.root.join("p");
        fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
        fs::write(dir.join(".claude-plugin").join("plugin.json"), manifest).unwrap();
        dir
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cometix"))
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .env("CLAUDE_CONFIG_DIR", self.root.join("cfg"))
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
fn fresh_plugin_reports_directory_checks_and_passes() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"A demo plugin","author":{"name":"Me"}}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("Validating plugin manifest: "), "out={text}");
    assert!(text.contains("Plugin directory checks for "), "out={text}");
    assert!(text.contains("× Found 2 problems the plugin directory refuses a submission for:"), "out={text}");
    assert!(text.contains("  > README.md: README missing (README_MISSING)."), "out={text}");
    assert!(text.contains("  > LICENSE: License missing (LICENSE_MISSING)."), "out={text}");
    assert!(text.contains("‼ Found 1 plugin directory warning:"), "out={text}");
    assert!(text.contains("  > .claude-plugin/plugin.json icon: No icon (ICON_MISSING)."), "out={text}");
    assert!(text.contains("These plugin directory checks do not change the result below."), "out={text}");
    assert!(text.ends_with("√ Validation passed\n"), "out={text}");
}

#[test]
fn invalid_manifest_fails_with_schema_message() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":""}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(1), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("× Found 1 error:"), "out={text}");
    assert!(text.contains("  > name: Plugin name cannot be empty"), "out={text}");
    assert!(text.ends_with("× Validation failed\n"), "out={text}");
}

#[test]
fn with_readme_license_icon_has_no_directory_problems() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"A demo plugin","license":"MIT","author":{"name":"Me"}}"#);
    // Long enough (>= 40 words) and mentions the install line to avoid advice.
    fs::write(
        dir.join("README.md"),
        "# demo\n\nDemo plugin that helps you automate common tasks. It reads your project files, summarizes them, and suggests improvements for your workflow. Install it with /plugin install demo --marketplace owner/repo and enjoy the results every day. It is fast, safe, and easy to configure for any team.\n",
    )
    .unwrap();
    fs::write(dir.join("LICENSE"), "MIT\n").unwrap();
    fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
    // A minimal PNG header declaring a 512x512 image (enough to be "usable").
    let png: Vec<u8> = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        2, 0, 0, 0, 2, 0, 8, 6, 0, 0, 0,
    ];
    fs::write(dir.join(".claude-plugin").join("icon.png"), &png).unwrap();
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    let text = stdout(&out);
    assert!(!text.contains("README_MISSING"), "out={text}");
    assert!(!text.contains("README_TRIVIAL"), "out={text}");
    assert!(!text.contains("LICENSE_MISSING"), "out={text}");
    assert!(!text.contains("ICON_MISSING"), "out={text}");
    assert!(!text.contains("ICON_INVALID"), "out={text}");
    assert!(!text.contains("i Advice"), "out={text}");
    // No problems: the explanatory line has no --profile directory tail.
    assert!(text.contains("These plugin directory checks do not change the result below.\n"), "out={text}");
    assert!(!text.contains("To fail on problems"), "out={text}");
    assert!(text.ends_with("√ Validation passed\n"), "out={text}");
}

#[test]
fn unusable_icon_is_icon_invalid_warning() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"}}"#);
    fs::write(
        dir.join("README.md"),
        "# demo\n\nDemo plugin that helps you automate common tasks. It reads your project files, summarizes them, and suggests improvements for your workflow. Install it with /plugin install demo --marketplace owner/repo and enjoy the results every day. It is fast, safe, and easy to configure for any team.\n",
    )
    .unwrap();
    fs::write(dir.join("LICENSE"), "MIT\n").unwrap();
    fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
    fs::write(dir.join(".claude-plugin").join("icon.png"), b"xxx").unwrap();
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("  > .claude-plugin/icon.png: Icon can\u{2019}t be used (ICON_INVALID)."),
        "out={text}"
    );
    // ICON_INVALID has no Fix line.
    assert!(!text.contains("Fix: Add a square PNG"), "out={text}");
    assert!(text.ends_with("√ Validation passed\n"), "out={text}");

    let j = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    let findings = v["directory"]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["code"], "ICON_INVALID");
    assert_eq!(findings[0]["file"], ".claude-plugin/icon.png");
    assert_eq!(findings[0]["fix"], serde_json::Value::Null);
}

#[test]
fn json_provides_lists_directory_components() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"}}"#);
    for (sub, file) in [
        ("skills/one", "SKILL.md"),
        ("agents", "helper.md"),
        ("commands", "cmd.md"),
    ] {
        let path = dir.join(sub);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(file), "---\nname: x\ndescription: y\n---\n\nbody\n").unwrap();
    }
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["contents"], serde_json::json!([]));
    assert_eq!(v["provides"]["skills"], serde_json::json!(["demo:one"]));
    assert_eq!(v["provides"]["commands"], serde_json::json!(["demo:cmd"]));
    assert_eq!(v["provides"]["agents"], serde_json::json!(["demo:helper"]));
    let unread = v["hosts"]["unread"].as_array().unwrap();
    assert_eq!(unread.len(), 2);
    assert_eq!(unread[0]["kind"], "skills");
    assert_eq!(unread[0]["name"], "demo:one");
    assert_eq!(unread[0]["reason"], "process");
    assert_eq!(unread[1]["kind"], "commands");
    assert_eq!(unread[1]["name"], "demo:cmd");
}

#[test]
fn json_provides_includes_hooks_mcp_lsp_styles_and_privacy() {
    let f = Fixture::new();
    let dir = f.plugin(
        r#"{"name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"},"hooks":"./hooks/hooks.json","lspServers":{"l":{"command":"node","extensionToLanguage":{".ts":"typescript"}}},"outputStyles":"./styles"}"#,
    );
    fs::create_dir_all(dir.join("hooks")).unwrap();
    fs::write(
        dir.join("hooks").join("hooks.json"),
        r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"echo a"}]}]}}"#,
    )
    .unwrap();
    fs::write(
        dir.join(".mcp.json"),
        r#"{"mcpServers":{"local":{"command":"cmd"},"remote":{"type":"http","url":"https://x.invalid/mcp"}}}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join("styles")).unwrap();
    fs::write(dir.join("styles").join("one.md"), "---\nname: one\n---\nbody\n").unwrap();

    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["provides"]["hooks"][0]["event"], "PreToolUse");
    assert_eq!(v["provides"]["hooks"][0]["command"], "echo a");
    assert_eq!(v["provides"]["mcpServers"][0]["name"], "local");
    assert_eq!(v["provides"]["mcpServers"][0]["type"], "stdio");
    assert_eq!(v["provides"]["mcpServers"][0]["target"], "cmd");
    assert_eq!(v["provides"]["mcpServers"][1]["name"], "remote");
    assert_eq!(v["provides"]["mcpServers"][1]["type"], "http");
    assert_eq!(v["provides"]["mcpServers"][1]["target"], "https://x.invalid/mcp");
    assert_eq!(v["provides"]["lspServers"][0]["name"], "l");
    assert_eq!(v["provides"]["lspServers"][0]["command"], "node");
    assert_eq!(v["provides"]["outputStyles"], serde_json::json!(["demo:one"]));
    // Remote MCP host shows up under hosts.named; only stdio/local is unread.
    assert_eq!(v["hosts"]["named"][0]["host"], "x.invalid");
    assert_eq!(v["hosts"]["named"][0]["sources"][0]["type"], "mcp");
    assert_eq!(v["hosts"]["named"][0]["sources"][0]["name"], "remote");
    let unread = v["hosts"]["unread"].as_array().unwrap();
    let kinds: Vec<String> = unread.iter().map(|u| u["kind"].as_str().unwrap().to_string()).collect();
    assert_eq!(kinds, vec!["hooks", "mcpServers", "lspServers"]);
    // No privacy URL declared -> warning.
    let codes: Vec<String> = v["directory"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect();
    assert!(codes.contains(&"PRIVACY_URL_MISSING".to_string()), "codes={codes:?}");
}

#[test]
fn schema_pointer_key_is_accepted_by_strict_validation() {
    let f = Fixture::new();
    let dir = f.plugin(
        r#"{"$schema":"https://anthropic.com/claude-code/plugin.schema.json","name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"}}"#,
    );
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["manifest"]["errors"], serde_json::json!([]));
    assert_eq!(v["success"], serde_json::json!(true));
}

#[test]
fn root_skill_is_reported_as_plugin_skill() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"}}"#);
    fs::write(dir.join("SKILL.md"), "---\nname: demo\ndescription: root skill\n---\n\nbody\n").unwrap();
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["provides"]["skills"], serde_json::json!(["demo:demo"]));
}

#[test]
fn strict_treats_warnings_as_errors() {
    let f = Fixture::new();
    // category (marketplace-only) + missing author are two manifest warnings.
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"d","category":"x"}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--strict"]);
    assert_eq!(out.status.code(), Some(1), "stderr={}", stderr(&out));
    assert!(
        stdout(&out).ends_with("× Validation failed (--strict treats warnings as errors)\n"),
        "out={}",
        stdout(&out)
    );
    let j = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--strict", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    assert_eq!(v["success"], serde_json::json!(false));
    assert_eq!(v["strict"], serde_json::json!(true));
    assert_eq!(v["directory"]["failure"], serde_json::Value::Null);
}

#[test]
fn strict_passes_when_there_are_no_warnings() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"Demo plugin","license":"MIT","author":{"name":"Me"}}"#);
    fs::write(
        dir.join("README.md"),
        "# demo\n\nDemo plugin that helps you automate common tasks. It reads your project files, summarizes them, and suggests improvements for your workflow. Install it with /plugin install demo --marketplace owner/repo and enjoy the results every day. It is fast, safe, and easy to configure for any team.\n",
    )
    .unwrap();
    fs::write(dir.join("LICENSE"), "MIT\n").unwrap();
    fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
    let png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 2, 0, 0, 0, 2, 0, 8, 6, 0, 0, 0];
    fs::write(dir.join(".claude-plugin").join("icon.png"), &png).unwrap();
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--strict", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "out={}", stdout(&out));
    assert_eq!(v["success"], serde_json::json!(true));
    assert_eq!(v["strict"], serde_json::json!(true));
}

#[test]
fn short_readme_is_trivial_and_gets_install_line_advice() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo2","version":"1.0.0","description":"Q plugin","license":"MIT","author":{"name":"Me"}}"#);
    fs::write(
        dir.join("README.md"),
        "# demo2\n\nThis plugin does useful things for your project. It helps a lot.\n",
    )
    .unwrap();
    fs::write(dir.join("LICENSE"), "MIT\n").unwrap();
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("  > README.md: README too short or couldn\u{2019}t be read (README_TRIVIAL). README has 14 words; at least 40 are required so the listing has a usable description."),
        "out={text}"
    );
    assert!(text.contains("i Advice (does not change the verdict):"), "out={text}");
    assert!(text.contains("This README has no line that installs \"demo2\" from a marketplace."), "out={text}");
    assert!(text.contains("/plugin install demo2 --marketplace <owner>/<repo>"), "out={text}");
    assert!(text.ends_with("√ Validation passed\n"), "out={text}");

    let j = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    assert_eq!(v["advice"].as_array().unwrap().len(), 1);
    assert_eq!(v["advice"][0]["installLine"], "/plugin install demo2 --marketplace <owner>/<repo>");
    let codes: Vec<String> = v["directory"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(codes, vec!["README_TRIVIAL", "ICON_MISSING"]);
}

#[test]
fn missing_path_reports_file_not_found() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "validate", "definitely/missing/path"]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains("  > file: File not found: "), "out={text}");
    assert!(text.ends_with("× Validation failed\n"), "out={text}");
}

#[test]
fn manifest_warnings_yield_passed_with_warnings() {
    let f = Fixture::new();
    // `category` is marketplace-only (warning) and author is missing (warning).
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"d","category":"x"}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("‼ Found 2 warnings:"), "out={text}");
    assert!(
        text.contains("  > category: Field 'category' belongs in the marketplace entry (marketplace.json), not plugin.json."),
        "out={text}"
    );
    assert!(text.contains("  > author: No author information provided."), "out={text}");
    assert!(text.ends_with("√ Validation passed with warnings\n"), "out={text}");
}

#[test]
fn name_with_spaces_is_an_error() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"p p","version":"1.0.0","description":"d"}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy()]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(
        text.contains("  > name: Plugin name cannot contain spaces. Use kebab-case (e.g., \"my-plugin\")"),
        "out={text}"
    );
    assert!(text.ends_with("× Validation failed\n"), "out={text}");
}

#[test]
fn json_report_shape_for_fresh_plugin() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"A demo plugin","author":{"name":"Me"}}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", stderr(&out));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["success"], serde_json::json!(true));
    assert_eq!(v["strict"], serde_json::json!(false));
    assert!(v["target"].as_str().unwrap().ends_with("plugin.json"));
    assert_eq!(v["manifest"]["type"], "plugin");
    assert_eq!(v["manifest"]["errors"], serde_json::json!([]));
    assert_eq!(v["manifest"]["notes"], serde_json::json!([]));
    assert_eq!(v["manifest"]["gatingHooks"], serde_json::json!([]));
    assert_eq!(v["contents"], serde_json::json!([]));
    assert_eq!(v["provides"]["skills"], serde_json::json!([]));
    assert_eq!(v["hosts"]["declared"]["plugin"], serde_json::json!(false));
    assert_eq!(v["advice"], serde_json::json!([]));
    let codes: Vec<String> = v["directory"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(codes, vec!["README_MISSING", "LICENSE_MISSING", "ICON_MISSING"]);
}

#[test]
fn json_report_for_invalid_manifest_has_null_provides() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":""}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["success"], serde_json::json!(false));
    assert_eq!(v["provides"], serde_json::Value::Null);
    assert_eq!(v["hosts"], serde_json::Value::Null);
    let first = &v["manifest"]["errors"][0];
    assert_eq!(first["path"], "name");
    assert_eq!(first["message"], "Plugin name cannot be empty");
    assert_eq!(first["code"], serde_json::Value::Null);
}

#[test]
fn json_report_for_warnings_sets_success_true() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"d","category":"x"}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["success"], serde_json::json!(true));
    assert_eq!(v["manifest"]["warnings"].as_array().unwrap().len(), 2);
    assert_eq!(v["manifest"]["warnings"][0]["path"], "category");
    assert_eq!(v["manifest"]["warnings"][0]["code"], serde_json::Value::Null);
}

#[test]
fn profile_directory_makes_blocking_problems_fatal() {
    let f = Fixture::new();
    let dir = f.plugin(r#"{"name":"demo","version":"1.0.0","description":"A demo plugin","author":{"name":"Me"}}"#);
    let out = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--profile", "directory"]);
    assert_eq!(out.status.code(), Some(1), "stderr={}", stderr(&out));
    let text = stdout(&out);
    // The explanatory "do not change the result" line is omitted in directory profile.
    assert!(!text.contains("These plugin directory checks do not change the result below."), "out={text}");
    assert!(
        text.ends_with(
            "× Validation failed (--profile directory: the plugin directory would refuse a submission of this plugin)\n"
        ),
        "out={text}"
    );

    let j = f.run(&["plugin", "validate", &dir.to_string_lossy(), "--profile", "directory", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    assert_eq!(v["success"], serde_json::json!(false));
    // provides is non-null because the manifest itself is valid.
    assert_eq!(v["provides"]["skills"], serde_json::json!([]));
    assert_eq!(v["directory"]["profile"], "directory");
    assert_eq!(
        v["directory"]["failure"],
        "--profile directory: the plugin directory would refuse a submission of this plugin"
    );
}
