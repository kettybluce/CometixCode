//! Shell `agents` command.
//!
//! Maps to: CC `claude agents`. `--json` prints active sessions (interactive and
//! background) as a JSON array; this build tracks no background/interactive
//! sessions in a standalone CLI process, so the list is empty. Without `--json`
//! the official command requires an interactive terminal (the agent view); when
//! output is piped/redirected it errors and points at `--json`, which we mirror.
//! Real background-session management (supervisor/attach/stop) is a later slice.

const HELP: &str = "Usage: cometix agents [options]

Manage background agents

Options:
  --add-dir <directory>                 Another directory Cometix can access in
                                        dispatched sessions (repeatable)
  --agent <agent>                       Default agent for sessions dispatched
                                        from agent view
  --all                                 With --json: also include completed
                                        background sessions
  --allow-dangerously-skip-permissions  Make bypass-permissions mode available
                                        to dispatched sessions
  --cwd <path>                          Show only background sessions started
                                        under <path>
  --dangerously-skip-permissions        Alias for --permission-mode
                                        bypassPermissions
  --effort <level>                      Default effort level for dispatched
                                        sessions
  -h, --help                            Display help for command
  --json                                Print active sessions as a JSON array
                                        and exit (works without a terminal)
  --mcp-config <config>                 MCP server configuration for dispatched
                                        sessions (repeatable)
  --model <model>                       Default model for dispatched sessions
  --permission-mode <mode>              Default permission mode for sessions";

pub fn maybe_run_agents_cli(argv: &[String]) -> Option<i32> {
    let index = argv.iter().position(|arg| arg == "agents")?;
    Some(run_agents(&argv[index + 1..]))
}

fn run_agents(args: &[String]) -> i32 {
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => {
                println!("{HELP}");
                return 0;
            }
            "--json" => json = true,
            "--all"
            | "--allow-dangerously-skip-permissions"
            | "--dangerously-skip-permissions" => {}
            // Value-taking options: consume the next token.
            "--add-dir" | "--agent" | "--cwd" | "--effort" | "--mcp-config" | "--model"
            | "--permission-mode" | "--permission-prompt-tool" => {
                index += 1;
            }
            other if other.starts_with("--") && other.contains('=') => {}
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {}
        }
        index += 1;
    }

    if !json {
        eprintln!(
            "'cometix agents' requires an interactive terminal (output is piped or redirected) — use 'cometix agents --json' for a machine-readable list."
        );
        return 1;
    }

    // No background or interactive sessions are tracked in a standalone CLI run.
    println!("[]");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_subcommand_and_indexes_args() {
        let argv: Vec<String> = ["cometix", "agents", "--json"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(maybe_run_agents_cli(&argv).is_some());
        let argv2: Vec<String> = ["cometix", "doctor"].iter().map(|s| s.to_string()).collect();
        assert!(maybe_run_agents_cli(&argv2).is_none());
    }
}
