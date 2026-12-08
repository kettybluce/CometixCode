//! Real-binary acceptance tests for `--help` on top-level commands that need a
//! network/server to run (install/update/setup-token/gateway).

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cometix"))
        .args(args)
        .env_clear()
        .env("HOME", std::env::temp_dir())
        .env("USERPROFILE", std::env::temp_dir())
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("DISABLE_TELEMETRY", "1")
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn stub_commands_print_real_help_and_exit_zero() {
    for (args, expected_usage) in [
        (["install", "--help"], "Usage: cometix install [options] [target]"),
        (["update", "--help"], "Usage: cometix update|upgrade [options]"),
        (["upgrade", "--help"], "Usage: cometix update|upgrade [options]"),
        (["setup-token", "--help"], "Usage: cometix setup-token [options]"),
        (["gateway", "--help"], "Usage: cometix gateway [options]"),
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(0), "args={args:?}");
        assert!(
            stdout(&out).starts_with(expected_usage),
            "args={args:?} out={}",
            stdout(&out)
        );
    }
}

#[test]
fn bare_help_still_shows_main_help() {
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).starts_with("Usage: cometix [options] [command] [prompt]"));
    assert!(stdout(&out).contains("CometixCode - starts an interactive session by default"));
}

#[test]
fn remote_control_help_is_available_and_aliased() {
    let out = run(&["remote-control", "--help"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    assert!(text.contains("Remote Control - Control local sessions from cometix.ai/code"), "out={text}");
    assert!(text.contains("USAGE\n  cometix remote-control [options]"), "out={text}");
    let alias = run(&["rc", "--help"]);
    assert_eq!(stdout(&alias), text);
}

#[test]
fn missing_required_argument_prints_usage_to_stderr() {
    for (command, usage) in [
        ("attach", "Usage: cometix attach <id|name>"),
        ("logs", "Usage: cometix logs <id|name>"),
        ("stop", "Usage: cometix stop <id>"),
        ("kill", "Usage: cometix stop <id>"),
        ("rm", "Usage: cometix rm <id> [--discard-unpushed <commit>@<worktree-id>] [--force-remove-worktree <worktree-id>]"),
        ("respawn", "usage: cometix respawn <id>|--all"),
    ] {
        let out = run(&[command]);
        assert_eq!(out.status.code(), Some(1), "command={command}");
        assert_eq!(stderr(&out).trim(), usage, "command={command}");
        assert!(stdout(&out).is_empty(), "command={command}");
    }
}

#[test]
fn background_and_review_commands_print_help() {
    for (args, expected_usage) in [
        (["attach", "--help"], "Usage: cometix attach <id|name>"),
        (["logs", "--help"], "Usage: cometix logs <id|name>"),
        (["stop", "--help"], "Usage: cometix stop <id>"),
        (["kill", "--help"], "Usage: cometix stop <id>"),
        (["rm", "--help"], "Usage: cometix rm <id>"),
        (["respawn", "--help"], "Usage: cometix respawn <id>|--all"),
        (["ultrareview", "--help"], "Usage: cometix ultrareview [target] [options]"),
        (["daemon", "--help"], "Usage: cometix daemon [subcommand] [options]"),
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(0), "args={args:?}");
        assert!(
            stdout(&out).starts_with(expected_usage),
            "args={args:?} out={}",
            stdout(&out)
        );
    }
}

#[test]
fn auth_status_is_not_preempted_by_the_non_tty_input_check() {
    // Regression: the "Input must be provided …" guard must run only after
    // subcommand dispatch, never before `auth`.
    let out = run(&["auth", "status"]);
    assert!(matches!(out.status.code(), Some(0) | Some(1)), "code={:?} stderr={}", out.status.code(), stderr(&out));
    assert!(stdout(&out).contains("\"loggedIn\""), "out={}", stdout(&out));
    assert!(!stderr(&out).contains("Input must be provided"), "err={}", stderr(&out));
}

#[test]
fn bare_non_tty_reports_input_required() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).is_empty(), "out={}", stdout(&out));
    assert!(
        stderr(&out)
            .contains("Input must be provided either through stdin or as a prompt argument when using --print"),
        "err={}",
        stderr(&out)
    );
}
