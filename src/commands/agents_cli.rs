//! Shell `agents` command.
//!
//! Maps to: CC `claude agents`. `--json` prints active sessions (interactive and
//! background) as a JSON array; this build tracks no background/interactive
//! sessions in a standalone CLI process, so the list is empty. Without `--json`
//! the official command requires an interactive terminal (the agent view); when
//! output is piped/redirected it errors and points at `--json`, which we mirror.
//! Real background-session management (supervisor/attach/stop) is a later slice.

const HELP: &str = "Usage: cometix agents [options]\n\nManage background agents\n\nOptions:\n  --add-dir <directory>                 Another directory Cometix can access in\n                                        dispatched sessions (repeatable)\n  --agent <agent>                       Default agent for sessions dispatched\n                                        from agent view. Overrides the 'agent'\n                                        setting.\n  --all                                 With --json: also include completed\n                                        background sessions\n  --allow-dangerously-skip-permissions  Make bypass-permissions mode available\n                                        to dispatched sessions without\n                                        defaulting to it\n  --cwd <path>                          Show only background sessions started\n                                        under <path>\n  --dangerously-skip-permissions        Alias for --permission-mode\n                                        bypassPermissions\n  --effort <level>                      Default effort level for sessions\n                                        dispatched from agent view\n  -h, --help                            Display help for command\n  --json                                Print active sessions (interactive and\n                                        background) as a JSON array and exit\n                                        (for scripts; works without a terminal)\n  --mcp-config <config>                 MCP server configuration to apply to\n                                        dispatched sessions (repeatable)\n  --model <model>                       Default model for sessions dispatched\n                                        from agent view\n  --permission-mode <mode>              Default permission mode for sessions\n                                        dispatched from agent view\n  --plugin-dir <path>                   Load plugins from this directory for the\n                                        agent view and dispatched sessions; a\n                                        folder of plugins loads each child\n                                        (repeatable)\n  --restricted                          Start dispatched sessions in restricted\n                                        mode\n  --setting-sources <sources>           Comma-separated list of setting sources\n                                        to load (user, project, local).\n  --settings <file-or-json>             Settings file or JSON string to apply to\n                                        the agent view and dispatched sessions\n  --strict-mcp-config                   Only use MCP servers from --mcp-config\n                                        in dispatched sessions";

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
