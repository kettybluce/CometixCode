//! Real-binary acceptance tests for `cometix purge`.
//!
//! Each case drives the built executable against an isolated `CLAUDE_CONFIG_DIR`
//! so it exercises the actual filesystem side effects and the exact output
//! envelope (plan block, item counting, confirmation/abort) rather than an
//! in-process approximation.

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn sanitize(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

struct Fixture {
    root: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cometix-purge-cli-{}",
            uuid::Uuid::new_v4()
        ));
        let home = root.join("config");
        fs::create_dir_all(&home).unwrap();
        Self { root, home }
    }

    fn project(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_project_dir(&self, project: &Path) {
        let dir = self
            .home
            .join("projects")
            .join(sanitize(&project.to_string_lossy()));
        fs::create_dir_all(dir.join("memory")).unwrap();
        fs::write(dir.join("sess.jsonl"), "{\"type\":\"user\"}").unwrap();
        fs::write(dir.join("memory").join("MEMORY.md"), "notes").unwrap();
    }

    fn project_dir(&self, project: &Path) -> PathBuf {
        self.home
            .join("projects")
            .join(sanitize(&project.to_string_lossy()))
    }

    fn write_config(&self, projects: &[&Path]) {
        let mut map = serde_json::Map::new();
        for project in projects {
            map.insert(
                project.to_string_lossy().into_owned(),
                json!({ "hasTrustDialogAccepted": true }),
            );
        }
        let value = json!({ "projects": Value::Object(map) });
        fs::write(
            self.home.join(".claude.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
    }

    fn read_config(&self) -> Value {
        serde_json::from_slice(&fs::read(self.home.join(".claude.json")).unwrap()).unwrap()
    }

    fn config_has(&self, project: &Path) -> bool {
        self.read_config()
            .get("projects")
            .and_then(Value::as_object)
            .map(|projects| projects.contains_key(&project.to_string_lossy().into_owned()))
            .unwrap_or(false)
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = stdin {
            use std::io::Write as _;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        } else {
            drop(child.stdin.take());
        }
        child.wait_with_output().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn purge_help_exits_zero() {
    let fixture = Fixture::new();
    let out = fixture.run(&["purge", "--help"], None);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.starts_with("Usage: cometix purge [options] [path]"));
    assert!(text.contains("--all              Delete data for every project"));
    assert!(text.contains("-y, --yes          Skip confirmation prompt"));
}

#[test]
fn purge_dry_run_reports_plan_and_keeps_files() {
    let fixture = Fixture::new();
    let project = fixture.project("projA");
    fixture.seed_project_dir(&project);
    fixture.write_config(&[&project]);

    let out = fixture.run(
        &["purge", "--dry-run", &project.to_string_lossy()],
        None,
    );
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains(&format!(
        "Purge plan for {}:",
        project.to_string_lossy()
    )));
    assert!(text.contains("           project transcripts (.jsonl) and memory/"));
    assert!(text.contains(&format!(
        "  config: projects[\"{}\"]",
        project.to_string_lossy()
    )));
    assert!(text.contains(
        "Purging deletes data only on this computer, not anything stored by Anthropic."
    ));
    assert!(text.contains("Dry run: 2 item(s) would be deleted."));
    // Nothing removed.
    assert!(fixture.project_dir(&project).exists());
    assert!(fixture.config_has(&project));
}

#[test]
fn purge_yes_deletes_project_dir_and_config_entry_only() {
    let fixture = Fixture::new();
    let keep = fixture.project("keepB");
    let victim = fixture.project("victimA");
    fixture.seed_project_dir(&keep);
    fixture.seed_project_dir(&victim);
    fixture.write_config(&[&keep, &victim]);

    let out = fixture.run(&["purge", "-y", &victim.to_string_lossy()], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(stdout(&out).contains(&format!(
        "Purged 2 item(s) for {}.",
        victim.to_string_lossy()
    )));

    assert!(!fixture.project_dir(&victim).exists(), "victim dir must be removed");
    assert!(!fixture.config_has(&victim), "victim config entry must be removed");
    assert!(fixture.project_dir(&keep).exists(), "other project dir preserved");
    assert!(fixture.config_has(&keep), "other project entry preserved");
}

#[test]
fn purge_all_dry_run_counts_dir_and_each_config_entry() {
    let fixture = Fixture::new();
    let a = fixture.project("allA");
    let b = fixture.project("allB");
    fixture.seed_project_dir(&a);
    fixture.seed_project_dir(&b);
    fixture.write_config(&[&a, &b]);

    let out = fixture.run(&["purge", "--dry-run", "--all"], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Purge plan for all projects:"));
    assert!(text.contains("all project transcripts (.jsonl) and memory/"));
    assert!(text.contains("Dry run: 3 item(s) would be deleted."));
}

#[test]
fn purge_all_removes_every_project_and_config_entries() {
    let fixture = Fixture::new();
    let a = fixture.project("rmA");
    let b = fixture.project("rmB");
    fixture.seed_project_dir(&a);
    fixture.seed_project_dir(&b);
    fixture.write_config(&[&a, &b]);

    let out = fixture.run(&["purge", "-y", "--all"], None);
    assert!(out.status.success(), "stderr={}", stderr(&out));
    assert!(stdout(&out).contains("Purged 3 item(s) across all projects."));
    assert!(!fixture.home.join("projects").exists());
    assert!(!fixture.config_has(&a));
    assert!(!fixture.config_has(&b));
}

#[test]
fn purge_reports_no_state_for_unknown_path() {
    let fixture = Fixture::new();
    let empty = fixture.project("empty");
    let out = fixture.run(&["purge", "--dry-run", &empty.to_string_lossy()], None);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("No Claude Code project data found for"));
    assert!(stderr(&out).contains("under"));
}

#[test]
fn purge_without_path_non_tty_requires_a_terminal() {
    let fixture = Fixture::new();
    // No path and not `--all`: the official CLI needs the keyboard and refuses
    // on a non-TTY, even for --dry-run/-y/-i.
    for args in [vec!["purge"], vec!["purge", "--dry-run"], vec!["purge", "-y"], vec!["purge", "-i"]] {
        let out = fixture.run(&args, None);
        assert_eq!(out.status.code(), Some(1), "args={args:?}");
        assert!(stdout(&out).is_empty(), "args={args:?}");
        let err = stderr(&out);
        assert!(err.contains("can't read the keyboard here"), "args={args:?} err={err}");
        assert!(err.contains("Or name a project path, without -i: cometix purge <path>."), "err={err}");
    }
}

#[test]
fn purge_rejects_all_with_path_and_unknown_option() {
    let fixture = Fixture::new();
    let project = fixture.project("x");
    let both = fixture.run(
        &["purge", "--dry-run", "--all", &project.to_string_lossy()],
        None,
    );
    assert!(!both.status.success());
    assert_eq!(
        stderr(&both).trim(),
        "Cannot specify both a path and --all."
    );

    let unknown = fixture.run(&["purge", "--bogus"], None);
    assert!(!unknown.status.success());
    assert_eq!(stderr(&unknown).trim(), "error: unknown option '--bogus'");
}

#[test]
fn purge_declining_confirmation_aborts_without_deleting() {
    let fixture = Fixture::new();
    let project = fixture.project("declined");
    fixture.seed_project_dir(&project);
    fixture.write_config(&[&project]);

    let out = fixture.run(&["purge", &project.to_string_lossy()], Some("n\n"));
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Aborted."));
    assert!(fixture.project_dir(&project).exists(), "declined purge keeps data");
    assert!(fixture.config_has(&project));
}
