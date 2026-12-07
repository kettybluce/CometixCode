//! Real-binary acceptance tests for `cometix plugin configure` with a plugin
//! that declares `userConfig`, and the install "options not yet set" notice.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const MANIFEST: &str = r#"{"name":"foo","version":"1.0.0","description":"Foo","userConfig":{"apiKey":{"type":"string","title":"API Key","description":"Your key"},"mode":{"type":"string","title":"Mode","description":"Which mode","default":"fast"},"verbose":{"type":"boolean","title":"Verbose","description":"Verbose output","default":false}}}"#;

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-cfg-uc-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(home.join("plugins")).unwrap();
        Self { root, home }
    }

    fn add_marketplace(&self) {
        let src = self.root.join("mkt");
        fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        fs::create_dir_all(src.join("foo").join(".claude-plugin")).unwrap();
        fs::write(src.join("foo").join(".claude-plugin").join("plugin.json"), MANIFEST).unwrap();
        fs::write(
            src.join(".claude-plugin").join("marketplace.json"),
            json!({"name":"mymkt","owner":{"name":"me"},"plugins":[{"name":"foo","source":"./foo","description":"Foo"}]}).to_string(),
        )
        .unwrap();
        assert!(self.run(&["plugin", "marketplace", "add", &src.to_string_lossy()], None).status.success());
    }

    fn install(&self) -> Output {
        self.add_marketplace();
        self.run(&["plugin", "install", "foo@mymkt"], None)
    }

    fn run(&self, args: &[&str], stdin: Option<&str>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cometix"));
        command
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_TELEMETRY", "1")
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(text) = stdin {
            use std::io::Write;
            child.stdin.as_mut().unwrap().write_all(text.as_bytes()).unwrap();
        }
        child.wait_with_output().unwrap()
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
fn install_notes_unset_user_config_then_configure_lists_and_saves() {
    let f = Fixture::new();
    let installed = f.install();
    assert!(installed.status.success(), "stderr={}", stderr(&installed));
    assert!(
        stdout(&installed).contains(
            "3 userConfig options not yet set — run /plugin configure foo@mymkt in CometixCode, or pass --config KEY=VALUE."
        ),
        "out={}",
        stdout(&installed)
    );

    let human = f.run(&["plugin", "configure", "foo@mymkt"], None);
    let text = stdout(&human);
    assert!(text.starts_with("Options for foo (foo@mymkt):"), "out={text}");
    assert!(text.contains("  > apiKey \u{2014} API Key (optional, not set)"), "out={text}");
    assert!(text.contains("  > verbose \u{2014} Verbose (optional, not set)"), "out={text}");

    let js = f.run(&["plugin", "configure", "foo@mymkt", "--json"], None);
    let v: Value = serde_json::from_slice(&js.stdout).unwrap();
    assert_eq!(v["pluginId"], "foo@mymkt");
    assert_eq!(v["displayName"], "foo");
    assert_eq!(v["inputs"]["apiKey"], "");
    assert_eq!(v["inputs"]["verbose"], "false");
    assert_eq!(v["choices"]["verbose"], json!(["true", "false"]));
    assert_eq!(v["configured"], json!([]));
    assert_eq!(v["unconfigured"], json!(["apiKey", "mode", "verbose"]));

    let saved = f.run(
        &["plugin", "configure", "foo@mymkt", "--values-stdin"],
        Some(r#"{"apiKey":"K1","mode":"slow"}"#),
    );
    assert!(saved.status.success(), "stderr={}", stderr(&saved));
    assert_eq!(stdout(&saved).trim(), "Configuration saved. Restart CometixCode to apply it.");

    let js2 = f.run(&["plugin", "configure", "foo@mymkt", "--json"], None);
    let v2: Value = serde_json::from_slice(&js2.stdout).unwrap();
    assert_eq!(v2["inputs"]["apiKey"], "K1");
    assert_eq!(v2["inputs"]["mode"], "slow");
    assert_eq!(v2["configured"], json!(["apiKey", "mode"]));
    assert_eq!(v2["unconfigured"], json!(["verbose"]));

    // Persisted under settings.pluginConfigs.
    let settings: Value = serde_json::from_slice(&fs::read(f.home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["pluginConfigs"]["foo@mymkt"]["options"]["apiKey"], "K1");
    assert_eq!(settings["pluginConfigs"]["foo@mymkt"]["options"]["mode"], "slow");
}

#[test]
fn install_with_config_applies_values_and_reduces_notice() {
    let f = Fixture::new();
    f.add_marketplace();
    let out = f.run(
        &["plugin", "install", "foo@mymkt", "--config", "apiKey=K1", "--config", "mode=slow"],
        None,
    );
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("√ Successfully installed plugin: foo@mymkt (scope: user)"), "out={text}");
    // One option (verbose) remains unset.
    assert!(
        text.contains("1 userConfig option not yet set — run /plugin configure foo@mymkt in CometixCode"),
        "out={text}"
    );
    let settings: Value = serde_json::from_slice(&fs::read(f.home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["pluginConfigs"]["foo@mymkt"]["options"]["apiKey"], "K1");
    assert_eq!(settings["pluginConfigs"]["foo@mymkt"]["options"]["mode"], "slow");
}
