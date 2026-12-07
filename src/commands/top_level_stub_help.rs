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

fn help_for(command: &str) -> Option<&'static str> {
    match command {
        "install" => Some(INSTALL),
        "update" | "upgrade" => Some(UPDATE),
        "setup-token" => Some(SETUP_TOKEN),
        "gateway" => Some(GATEWAY),
        _ => None,
    }
}

/// If `argv` is `<stub-command> ... --help`, print that command's help and
/// return `Some(0)`. Returns `None` for anything else (so dispatch continues).
pub fn maybe_run(argv: &[String]) -> Option<i32> {
    let has_help = argv.iter().any(|arg| arg == "-h" || arg == "--help");
    if !has_help {
        return None;
    }
    let command = argv
        .iter()
        .skip(1)
        .find(|arg| !arg.starts_with('-'))?
        .as_str();
    let text = help_for(command)?;
    println!("{text}");
    Some(0)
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
