//! Real-binary acceptance tests for `cometix plugin init|new`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cometix-plugin-init-{}", uuid::Uuid::new_v4()));
        let home = root.join("config");
        fs::create_dir_all(&home).unwrap();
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

    fn target(&self, name: &str) -> PathBuf {
        self.home.join("skills").join(name)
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
fn init_creates_base_scaffold_and_message() {
    let f = Fixture::new();
    let out = f.run(&[
        "plugin", "init", "demo", "--author", "Me", "--author-email", "me@x.com", "--description", "A demo plugin",
    ]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.starts_with("√ Created plugin \"demo\" at ~"), "out={text}");
    assert!(text.contains("It will auto-load next session as demo@skills-dir."));
    assert!(text.contains("Disable: cometix plugin disable demo@skills-dir."));

    let target = f.target("demo");
    let plugin_json = fs::read_to_string(target.join(".claude-plugin").join("plugin.json")).unwrap();
    assert!(plugin_json.contains("\"name\": \"demo\""));
    assert!(plugin_json.contains("\"version\": \"0.1.0\""));
    assert!(plugin_json.contains("\"description\": \"A demo plugin\""));
    assert!(plugin_json.contains("\"email\": \"me@x.com\""));
    assert!(plugin_json.contains("\"skills\": [\n    \"./\"\n  ]"));

    let skill = fs::read_to_string(target.join("SKILL.md")).unwrap();
    assert!(skill.starts_with("---\nname: demo\ndescription: TODO —"));
    assert!(skill.ends_with("TODO: what this skill does, and the steps Claude should take.\n"));
}

#[test]
fn init_with_components_creates_example_files() {
    let f = Fixture::new();
    let out = f.run(&[
        "plugin", "init", "demo", "--with", "agents", "hooks", "mcp",
    ]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let target = f.target("demo");
    assert!(target.join("agents").join("example.md").exists());
    assert!(target.join("hooks").join("hooks.json").exists());
    assert!(target.join("hooks-handlers").join("on-session-start.ts").exists());
    assert!(target.join(".mcp.json").exists());
}

#[test]
fn init_existing_without_force_fails_and_force_overwrites() {
    let f = Fixture::new();
    assert!(f.run(&["plugin", "init", "demo"]).status.success());
    let again = f.run(&["plugin", "init", "demo"]);
    assert!(!again.status.success());
    assert!(
        stderr(&again).contains("already exists. Use --force to overwrite."),
        "stderr={}",
        stderr(&again)
    );
    let forced = f.run(&["plugin", "init", "demo", "--force"]);
    assert!(forced.status.success(), "stderr={}", stderr(&forced));
}

#[test]
fn init_missing_name_errors() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "init"]);
    assert!(!out.status.success());
    assert_eq!(stderr(&out).trim(), "error: missing required argument 'name'");
}

#[test]
fn init_help_exits_zero() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "init", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix plugin init|new [options] <name>"));
}

#[test]
fn init_defaults_description_and_scaffolds_skills_template() {
    let f = Fixture::new();
    let out = f.run(&["plugin", "init", "demo", "--with", "skills"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let target = f.target("demo");
    let manifest = fs::read_to_string(target.join(".claude-plugin").join("plugin.json")).unwrap();
    // Unset description falls back to the official placeholder.
    assert!(manifest.contains("\"description\": \"TODO: describe what this plugin provides\""), "manifest={manifest}");
    // `--with skills` adds the example skill template.
    assert!(target.join("skills").join("example").join("SKILL.md").exists());
}

