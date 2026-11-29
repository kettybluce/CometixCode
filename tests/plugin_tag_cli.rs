//! Real-binary acceptance tests for `cometix plugin tag` (operates on a temp git repo).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Fixture {
    repo: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new(manifest: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("cometix-plugin-tag-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        let home = root.join("config");
        fs::create_dir_all(repo.join(".claude-plugin")).unwrap();
        fs::create_dir_all(&home).unwrap();
        if let Some(json) = manifest {
            fs::write(repo.join(".claude-plugin").join("plugin.json"), json).unwrap();
        }
        let fixture = Self { repo, home };
        fixture.git(&["init", "-q"]);
        fixture.git(&["config", "user.email", "a@b.c"]);
        fixture.git(&["config", "user.name", "t"]);
        fixture.git(&["add", "-A"]);
        fixture.git(&["commit", "-qm", "init", "--allow-empty"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> Output {
        Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .output()
            .unwrap()
    }

    fn git_ok(&self, args: &[&str]) -> String {
        let out = self.git(args);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn run(&self, args: &[&str]) -> Output {
        // Keep PATH (so the binary can invoke git); isolate only the config/home.
        Command::new(env!("CARGO_BIN_EXE_cometix"))
            .args(args)
            .current_dir(&self.repo)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("DISABLE_TELEMETRY", "1")
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(root) = self.repo.parent() {
            let _ = fs::remove_dir_all(root);
        }
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn full_manifest() -> &'static str {
    r#"{"name":"demo","version":"1.2.3","description":"d","author":{"name":"me"}}"#
}

#[test]
fn tag_dry_run_prints_plan_without_creating() {
    let f = Fixture::new(Some(full_manifest()));
    let out = f.run(&["plugin", "tag", "--dry-run"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Plugin:  demo\n"));
    assert!(text.contains("Version: 1.2.3 (from plugin.json)\n"));
    assert!(text.contains("Tag:     demo--v1.2.3\n"));
    assert!(text.contains("√ Dry run — would create tag demo--v1.2.3 at HEAD in"));
    assert!(text.contains("tag -a demo--v1.2.3 -m \"demo 1.2.3\""));
    assert!(text.contains("push origin refs/tags/demo--v1.2.3"));
    assert_eq!(f.git_ok(&["tag", "-l"]), "", "dry-run must not create a tag");
}

#[test]
fn tag_creates_annotated_tag_and_rejects_duplicate() {
    let f = Fixture::new(Some(full_manifest()));
    let out = f.run(&["plugin", "tag"]);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(stdout(&out).contains("√ Created tag demo--v1.2.3"));
    assert!(stdout(&out).contains("Push with: git -C"));
    assert_eq!(f.git_ok(&["tag", "-l", "demo--v1.2.3"]), "demo--v1.2.3");

    let again = f.run(&["plugin", "tag"]);
    assert!(!again.status.success());
    assert!(
        stdout(&again).contains("× Tag \"demo--v1.2.3\" already exists locally."),
        "out={}",
        stdout(&again)
    );

    let forced = f.run(&["plugin", "tag", "--force"]);
    assert!(forced.status.success(), "stderr={}", stderr(&forced));
    assert!(stdout(&forced).contains("push --force origin refs/tags/demo--v1.2.3"));
}

#[test]
fn tag_missing_manifest_and_missing_version() {
    let none = Fixture::new(None);
    let out = none.run(&["plugin", "tag", "--dry-run"]);
    assert!(!out.status.success());
    assert!(stdout(&out).contains("× No plugin manifest found. Expected"));

    let nover = Fixture::new(Some(r#"{"name":"demo","description":"d","author":{"name":"me"}}"#));
    let out = nover.run(&["plugin", "tag", "--dry-run"]);
    assert!(!out.status.success());
    let text = stdout(&out);
    assert!(text.contains("‼ .claude-plugin"));
    assert!(text.contains("No version specified"));
    assert!(text.to_lowercase().contains("no version to tag"));
}

#[test]
fn tag_dirty_tree_blocks_without_force() {
    let f = Fixture::new(Some(full_manifest()));
    fs::write(f.repo.join("dirty.txt"), "x").unwrap();
    let out = f.run(&["plugin", "tag"]);
    assert!(!out.status.success());
    let text = stdout(&out);
    assert!(text.contains("× Uncommitted changes affecting this release"));
    assert!(text.contains("dirty.txt"), "out={text}");

    // --force proceeds past the dirty check.
    let forced = f.run(&["plugin", "tag", "--force", "--dry-run"]);
    assert!(forced.status.success(), "stderr={}", stderr(&forced));
}

#[test]
fn tag_help_exits_zero() {
    let f = Fixture::new(Some(full_manifest()));
    let out = f.run(&["plugin", "tag", "--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).starts_with("Usage: cometix plugin tag [options] [path]"));
}
