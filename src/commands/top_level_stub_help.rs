//! `--help` for top-level commands that are otherwise `Unimplemented`.
//!
//! These commands need a network/server/account to actually run, so they stay
//! unimplemented — but the official CLI prints real help (exit 0) for
//! `<cmd> --help`. Matching that help is locally verifiable and keeps the CLI
//! surface honest instead of failing with `Unimplemented: <cmd>`.

const INSTALL: &str = "Usage: cometix install [options] [target]

Install the Claude Code native build. Use [target] to pick a version (stable,
latest, or a version number)

Options:
  --force     Install even if already installed
  -h, --help  Display help for command";

const UPDATE: &str = "Usage: cometix update|upgrade [options]

Check for updates and install if available; package-manager installs update
through the package manager

Options:
  -h, --help  Display help for command";

const SETUP_TOKEN: &str = "Usage: cometix setup-token [options]

Set up a long-lived authentication token (requires Claude subscription)

Options:
  -h, --help  Display help for command";

const GATEWAY: &str = "Usage: cometix gateway [options]

Run the enterprise auth/telemetry gateway

Options:
  --config <path>  Path to gateway YAML config
  -h, --help       Display help for command";

const ATTACH: &str = "Usage: cometix attach <id|name>

  Open the background session in this terminal. \u{2190} returns to agent view, Ctrl+Z drops back to your shell. The session keeps running either way. Part of the session name works in place of the id. Put a name with spaces in quotes.";

const LOGS: &str = "Usage: cometix logs <id|name>

  Print the background session's recent terminal output. Part of the session name works in place of the id. Put a name with spaces in quotes.";

const STOP: &str = "Usage: cometix stop <id>

  Stop a background session. Its conversation is kept; resume it later with `cometix attach <id>`.";

const RM: &str = "Usage: cometix rm <id> [--discard-unpushed <commit>@<worktree-id>] [--force-remove-worktree <worktree-id>]

  If it's safe, remove a background session from the list and delete its worktree. Its conversation is kept: `cometix --resume` lists it. Unlike `stop`, works on already-exited sessions.
  --discard-unpushed <commit>@<worktree-id>  also discard the worktree's unpushed commits (and any uncommitted changes) while it is still the same worktree at that commit \u{2014} pass the value a previous 'cometix rm <id>' reported
  --force-remove-worktree <worktree-id>      delete the worktree directory even though the WorktreeRemove hook or git couldn't remove it (its repository must list it as a worktree, or have dropped it in a removal that couldn't delete it; no uncommitted changes to tracked files, submodules included; the branch is kept) \u{2014} pass the value a previous 'cometix rm <id>' reported";

const RESPAWN: &str = "Usage: cometix respawn <id>|--all

  Restart a background session (or all of them) so it picks up the current Claude binary.";

const ULTRAREVIEW: &str = "Usage: cometix ultrareview [target] [options]

Run a cloud-hosted multi-agent code review of the current branch (or a PR number
/ base branch) and print the findings

Options:
  -h, --help           Display help for command
  --json               Print the raw bugs.json payload instead of formatted
                       findings
  --no-post            Don't post the findings to the PR (the default)
  --post               Post the finished review's findings to the PR as you (PR
                       targets only; one plain comment, not a review)
  --timeout <minutes>  Maximum minutes to wait for the review to finish
                       (default: 45)
  --trust-workspace    Trust the current folder for this run only, without
                       asking (for scripts and CI). Takes no value: put a PR
                       number or base branch before it. Use it only on folders
                       you trust: the folder's git configuration and Claude Code
                       project settings can run programs";

const DAEMON: &str = "Usage: cometix daemon [subcommand] [options]

Service lifecycle:
  run [json-path]   Run the supervisor in the foreground (default when piped)
  status            Show daemon pid, version, uptime
  logs              Tail the daemon log (Ctrl-C to stop)
  uninstall         Remove the background service (launchctl/systemd)
  stop              Shut down the supervisor and terminate background sessions
                      --any           also stop a transient (non-service) daemon
                      --keep-workers  leave detached sessions running

  Service install is disabled in this version \u{2014} the daemon runs on demand and
  exits once no client is connected and no background session is running.

  Idle background sessions usually stop after about an hour. A session you
  moved to the background with \u{2190} before typing anything usually stops after
  about 5 minutes, or right away if you exit agent view.

Options:
  --json-path <p>   Config file (default: ~/.claude/daemon.json)
  --log-file <p>    Log file (default: ~/.claude/daemon.log)
  --help, -h        Show this help";

/// Official `remote-control`/`rc` help, copied verbatim; the portable binary
/// name is substituted at print time so `claude`/`claude.ai` become
/// `cometix`/`cometix.ai` while `Claude` (product) and `.claude` paths stay.
const REMOTE_CONTROL: &str = include_str!("stub_remote_control.txt");

fn help_for(command: &str) -> Option<&'static str> {
    match command {
        "install" => Some(INSTALL),
        "update" | "upgrade" => Some(UPDATE),
        "setup-token" => Some(SETUP_TOKEN),
        "gateway" => Some(GATEWAY),
        "attach" => Some(ATTACH),
        "logs" => Some(LOGS),
        "stop" | "kill" => Some(STOP),
        "rm" => Some(RM),
        "respawn" => Some(RESPAWN),
        "ultrareview" => Some(ULTRAREVIEW),
        "daemon" => Some(DAEMON),
        _ => None,
    }
}

/// One-line usage the official CLI prints to stderr when a required argument is
/// missing (note `respawn` uses a lowercase `usage:` prefix).
fn missing_arg_usage(command: &str) -> Option<&'static str> {
    match command {
        "attach" => Some("Usage: cometix attach <id|name>"),
        "logs" => Some("Usage: cometix logs <id|name>"),
        "stop" | "kill" => Some("Usage: cometix stop <id>"),
        "rm" => Some("Usage: cometix rm <id> [--discard-unpushed <commit>@<worktree-id>] [--force-remove-worktree <worktree-id>]"),
        "respawn" => Some("usage: cometix respawn <id>|--all"),
        _ => None,
    }
}

/// If `argv` is `<stub-command> ... --help`, print that command's help; if it is
/// a stub command missing a required argument, print the official usage line to
/// stderr. Returns `Some(code)` when it handled the invocation.
pub fn maybe_run(argv: &[String]) -> Option<i32> {
    let command = argv
        .iter()
        .skip(1)
        .find(|arg| !arg.starts_with('-'))?
        .as_str();
    let rest: Vec<&String> = {
        let index = argv.iter().position(|arg| arg == command).unwrap_or(0);
        argv.iter().skip(index + 1).collect()
    };

    if argv.iter().any(|arg| arg == "-h" || arg == "--help") {
        let text = match command {
            "remote-control" | "rc" => REMOTE_CONTROL.replace("claude", "cometix"),
            _ => help_for(command)?.to_string(),
        };
        println!("{text}");
        return Some(0);
    }

    if let Some(usage) = missing_arg_usage(command) {
        let has_positional = rest.iter().any(|arg| !arg.starts_with('-'));
        let has_all = rest.iter().any(|arg| arg.as_str() == "--all");
        let missing = if command == "respawn" {
            !has_positional && !has_all
        } else {
            !has_positional
        };
        if missing {
            eprintln!("{usage}");
            return Some(1);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_help_for_stub_commands() {
        assert!(help_for("install").is_some());
        assert!(help_for("upgrade").is_some());
        assert!(help_for("setsup-token").is_none());
    }
}
