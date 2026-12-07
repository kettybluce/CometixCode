//! `/mcp` command seam.
//! Maps to official `src/commands/mcp/mcp.tsx`.
//!
//! Item-2 state delegates UI to `components/mcp/MCPSettings.tsx` and
//! `MCPReconnect.tsx` equivalents. Toggle/reconnect dispatch stays at the
//! command/component seam and forwards runtime work to `services/mcp/*`, matching
//! official `useMcpToggleEnabled()` / `useMcpReconnect()` boundaries.

use crate::components::mcp::MCPSettings;
use crate::components::mcp::mcp_reconnect::MCPReconnect;
use crate::services::mcp::types::{McpServerConnection, McpServerConnectionType};
use crate::utils::process_env::JsTruthy;
use crate::utils::settings::constants::SettingSource;
use crate::utils::settings::get_settings_file_path_for_source;
use iocraft::prelude::*;
use serde_json::Value;
use std::io::{BufRead, IsTerminal, Read};

#[cfg(test)]
pub const NO_MCP_SERVERS_CONFIGURED: &str =
    crate::components::mcp::mcp_settings::NO_MCP_SERVERS_CONFIGURED;

/// Maps to: CC `commands/mcp/xaaIdpCommand.ts#registerMcpXaaIdpCommand`.
///
/// This is intentionally a thin CLI surface: it parses flags, writes the
/// non-secret `settings.xaaIdp` config, and dispatches secret/cache/login work
/// to `services/mcp/xaa.rs`.
pub fn maybe_run_mcp_xaa_cli(argv: &[String], rt: &tokio::runtime::Runtime) -> Option<i32> {
    let mcp_index = argv.iter().position(|arg| arg == "mcp")?;
    if argv.get(mcp_index + 1).map(String::as_str) != Some("xaa") {
        return None;
    }
    if !crate::services::mcp::xaa_idp_login::is_xaa_enabled() {
        eprintln!("error: unknown command 'xaa'");
        return Some(1);
    }
    let args = &argv[mcp_index + 2..];
    Some(match run_mcp_xaa_cli(args, rt) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    })
}

const MCP_HELP: &str = "Usage: cometix mcp [options] [command]\n\nConfigure and manage MCP servers\n\nOptions:\n  -h, --help                            Display help for command\n\nCommands:\n  add [options] <name> <commandOrUrl> [args...]\n      Add an MCP server\n  add-from-claude-desktop [options]     Import MCP servers from Claude Desktop\n                                        (Mac and WSL only)\n  add-json [options] <name> <json>      Add an MCP server (stdio, SSE, HTTP, or\n                                        WebSocket) with a JSON string, or - to\n                                        read it from stdin\n  get <name>                            Get details about an MCP server.\n                                        Unapproved .mcp.json servers are shown\n                                        as \u{23f8} Pending approval and not connected\n                                        to; approved servers are health-checked\n                                        unless disabled for this project.\n  help [command]                        display help for command\n  list                                  List configured MCP servers. Unapproved\n                                        .mcp.json servers are shown as \u{23f8} Pending\n                                        approval and not connected to; approved\n                                        servers are health-checked unless\n                                        disabled for this project.\n  login [options] <name>                Authenticate with an MCP server (HTTP,\n                                        SSE, or claude.ai connector)\n  logout <name>                         Clear stored OAuth credentials for an\n                                        MCP server\n  remove [options] <name>               Remove an MCP server\n  reset-project-choices                 Reset all approved and rejected\n                                        project-scoped (.mcp.json) servers\n                                        within this project\n  serve [options]                       Start the Claude Code MCP server";

/// Handle the non-interactive MCP configuration commands that must run before
/// the retained TUI starts. This mirrors Claude Code's `mcp add-json` command;
/// the `-` payload is read from stdin so secrets never appear in argv/history.
pub fn maybe_run_mcp_cli(argv: &[String]) -> Option<i32> {
    let mcp_index = argv.iter().position(|arg| arg == "mcp")?;
    let rest = &argv[mcp_index + 1..];
    if rest.is_empty() {
        eprintln!("{MCP_HELP}");
        return Some(1);
    }
    if rest[0] == "-h" || rest[0] == "--help" {
        println!("{MCP_HELP}");
        return Some(0);
    }
    let subcommand = rest[0].as_str();
    let args = &rest[1..];
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        match subcommand {
            "add-json" => print_mcp_add_json_help(),
            "add" => print_mcp_add_help(),
            "add-from-claude-desktop" => print_mcp_add_from_claude_desktop_help(),
            "get" => print_mcp_get_help(),
            "list" => print_mcp_list_help(),
            "login" => print_mcp_login_help(),
            "logout" => print_mcp_logout_help(),
            "remove" => print_mcp_remove_help(),
            "reset-project-choices" => print_mcp_reset_project_choices_help(),
            "serve" => crate::entrypoints::mcp::print_help(),
            _ => return None,
        }
        return Some(0);
    }

    match subcommand {
        "serve" => Some(match crate::entrypoints::mcp::run(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "add" => Some(match run_mcp_add_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "add-json" => Some(match run_mcp_add_json_cli(args) {
            Ok((name, scope, kind)) => {
                println!("Added {kind} MCP server {name} to {scope} config");
                0
            }
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "add-from-claude-desktop" => Some(match run_mcp_add_from_claude_desktop_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "login" => Some(match run_mcp_login_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "logout" => Some(match run_mcp_logout_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "get" => Some(match run_mcp_get_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                let text = error.to_string();
                if text.starts_with("No MCP server named ") || text.starts_with("error:") {
                    eprintln!("{error}");
                } else {
                    eprintln!("Error: {error}");
                }
                1
            }
        }),
        "remove" => Some(match run_mcp_remove_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "reset-project-choices" => Some(match run_mcp_reset_project_choices_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }),
        "list" => Some(match run_mcp_list_cli(args) {
            Ok(()) => 0,
            Err(error) => {
                let text = error.to_string();
                if text.starts_with("error:") {
                    eprintln!("{error}");
                } else {
                    eprintln!("Error: {error}");
                }
                1
            }
        }),
        _ => None,
    }
}

const MCP_ADD_JSON_MAX_STDIN_BYTES: usize = 1024 * 1024;

fn print_mcp_add_help() {
    println!(
        r#"Usage: cometix mcp add [options] <name> <commandOrUrl> [args...]

Add an MCP server to Claude Code.

Examples:
  # Add HTTP server:
  cometix mcp add --transport http sentry https://mcp.sentry.dev/mcp

  # Add HTTP server with headers:
  cometix mcp add --transport http corridor https://app.corridor.dev/api/mcp --header "Authorization: Bearer ..."

  # Add stdio server with environment variables:
  cometix mcp add my-server -e API_KEY=xxx -- node ./my-server.js

  # Add stdio server with subprocess flags:
  cometix mcp add my-server -- my-command --some-flag arg1

Options:
  --callback-port <port>       Fixed port for OAuth callback (for servers
                               requiring pre-registered redirect URIs)
  --client-id <clientId>       OAuth client ID for HTTP/SSE servers
  --client-secret              Prompt for OAuth client secret (or set
                               MCP_CLIENT_SECRET env var)
  -e, --env <env...>           Set environment variables (e.g. -e KEY=value)
  -H, --header <header...>     Set headers for HTTP/SSE servers, repeat for more
                               (e.g. -H "X-Api-Key: abc123")
  -h, --help                   Display help for command
  -s, --scope <scope>          Configuration scope (local, user, or project)
                               (default: "local")
  -t, --transport <transport>  Transport type (stdio, sse, http). Defaults to
                               stdio."#
    );
}

fn print_mcp_add_json_help() {
    println!(
        "Usage: cometix mcp add-json [options] <name> <json>\n\nAdd an MCP server (stdio, SSE, HTTP, or WebSocket) with a JSON string, or - to\nread it from stdin\n\nOptions:\n  --client-secret      Prompt for OAuth client secret (or set MCP_CLIENT_SECRET\n                       env var)\n  -h, --help           Display help for command\n  -s, --scope <scope>  Configuration scope (local, user, or project) (default:\n                       \"local\")"
    );
}

fn print_mcp_add_from_claude_desktop_help() {
    println!(
        "Usage: cometix mcp add-from-claude-desktop [options]\n\nImport MCP servers from Claude Desktop (Mac and WSL only)\n\nOptions:\n  -h, --help           Display help for command\n  -s, --scope <scope>  Configuration scope (local, user, or project) (default:\n                       \"local\")"
    );
}

fn print_mcp_login_help() {
    println!(
        "Usage: cometix mcp login [options] <name>\n\nAuthenticate with an MCP server (HTTP, SSE, or claude.ai connector)\n\nOptions:\n  -h, --help    Display help for command\n  --no-browser  Print the authorization URL instead of opening a browser (for\n                SSH or no-browser sessions — paste the redirect URL back when\n                prompted)"
    );
}

fn print_mcp_logout_help() {
    println!(
        "Usage: cometix mcp logout [options] <name>\n\nClear stored OAuth credentials for an MCP server\n\nOptions:\n  -h, --help  Display help for command"
    );
}

fn print_mcp_get_help() {
    println!(
        "Usage: cometix mcp get [options] <name>\n\nGet details about an MCP server. Unapproved .mcp.json servers are shown as ⏸\nPending approval and not connected to; approved servers are health-checked\nunless disabled for this project.\n\nOptions:\n  -h, --help  Display help for command"
    );
}

fn print_mcp_list_help() {
    println!(
        "Usage: cometix mcp list [options]\n\nList configured MCP servers. Unapproved .mcp.json servers are shown as ⏸ Pending\napproval and not connected to; approved servers are health-checked unless\ndisabled for this project.\n\nOptions:\n  -h, --help  Display help for command"
    );
}

fn print_mcp_remove_help() {
    println!(
        "Usage: cometix mcp remove [options] <name>\n\nRemove an MCP server\n\nOptions:\n  -h, --help           Display help for command\n  -s, --scope <scope>  Configuration scope (local, user, or project); if not\n                       set, removes it from whichever scope has it"
    );
}

fn print_mcp_reset_project_choices_help() {
    println!(
        "Usage: cometix mcp reset-project-choices [options]\n\nReset all approved and rejected project-scoped (.mcp.json) servers within this\nproject\n\nOptions:\n  -h, --help  Display help for command"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum McpListState {
    Connected,
    Failed,
    NeedsAuth,
    Pending,
    PendingApproval,
    Disabled,
}

impl McpListState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Failed => "failed",
            Self::NeedsAuth => "needs authentication",
            Self::Pending => "pending",
            Self::PendingApproval => "pending approval",
            Self::Disabled => "disabled",
        }
    }

    fn as_get_status(self) -> &'static str {
        match self {
            Self::Connected => "√ Connected",
            Self::Failed => "× Failed to connect",
            Self::NeedsAuth => "! Needs authentication",
            Self::PendingApproval => "⏸ Pending approval (run `claude` to approve)",
            Self::Pending | Self::Disabled => "- Not configured",
        }
    }
}

struct McpListRow {
    name: String,
    config: crate::services::mcp::types::ScopedMcpServerConfig,
    state: Option<McpListState>,
}

fn project_mcp_list_state(name: &str) -> Option<McpListState> {
    let status = crate::services::mcp::utils::get_project_mcp_server_status_from_settings(
        name,
        &crate::utils::settings::get_initial_settings(),
        crate::utils::settings::is_setting_source_enabled(
            crate::utils::settings::SettingSource::Project,
        ),
        crate::utils::settings::has_skip_dangerous_mode_permission_prompt(),
        false,
    );
    match status {
        crate::services::mcp::utils::ProjectMcpServerStatus::Pending => {
            Some(McpListState::PendingApproval)
        }
        crate::services::mcp::utils::ProjectMcpServerStatus::Rejected => {
            Some(McpListState::Disabled)
        }
        crate::services::mcp::utils::ProjectMcpServerStatus::Approved => None,
    }
}

fn mcp_list_rows(runtime: &tokio::runtime::Runtime) -> anyhow::Result<Vec<McpListRow>> {
    use crate::services::mcp::config::{get_all_mcp_configs, get_mcp_configs_by_scope_readonly};
    use crate::services::mcp::types::ConfigScope;

    let global_config = crate::utils::config::load_global_config();
    let project_config = crate::utils::config::get_current_project_config();
    let configured = runtime.block_on(get_all_mcp_configs(&global_config, &project_config))?;

    let mut rows = configured
        .servers
        .into_iter()
        .map(|(name, config)| McpListRow {
            state: if config.scope == ConfigScope::Project {
                project_mcp_list_state(&name)
            } else {
                crate::services::mcp::config::is_mcp_server_disabled_in_project_config(
                    &name,
                    &project_config,
                )
                .then_some(McpListState::Disabled)
            },
            name,
            config,
        })
        .collect::<Vec<_>>();
    let existing = rows
        .iter()
        .map(|row| row.name.clone())
        .collect::<std::collections::HashSet<_>>();

    if !crate::services::mcp::config::does_enterprise_mcp_config_exist_readonly() {
        let project_servers = get_mcp_configs_by_scope_readonly(
            ConfigScope::Project,
            &global_config,
            &project_config,
        );
        for (name, config) in project_servers.servers {
            if existing.contains(&name) {
                continue;
            }
            let state = project_mcp_list_state(&name);
            rows.push(McpListRow {
                name,
                config,
                state,
            });
        }

        // Configured servers omitted from the active aggregate are either
        // disabled by project settings or hidden by policy. Retain explicitly
        // disabled user/local entries in the list without trying to connect.
        for scope in [ConfigScope::User, ConfigScope::Project, ConfigScope::Local] {
            let scoped = get_mcp_configs_by_scope_readonly(scope, &global_config, &project_config);
            for (name, config) in scoped.servers {
                if existing.contains(&name)
                    || rows.iter().any(|row| row.name == name)
                    || !crate::services::mcp::config::is_mcp_server_disabled_in_project_config(
                        &name,
                        &project_config,
                    )
                {
                    continue;
                }
                rows.push(McpListRow {
                    name,
                    config,
                    state: Some(McpListState::Disabled),
                });
            }
        }
    }

    Ok(rows)
}

fn mcp_scope_label(scope: crate::services::mcp::types::ConfigScope) -> &'static str {
    use crate::services::mcp::types::ConfigScope;

    match scope {
        ConfigScope::Local => "Local config (private to you in this project)",
        ConfigScope::Project => "Project config (shared via .mcp.json)",
        ConfigScope::User => "User config (available in all your projects)",
        ConfigScope::Dynamic => "Dynamic config (from command line)",
        ConfigScope::Enterprise => "Enterprise config (managed by your organization)",
        ConfigScope::Managed => "Managed settings (provided by your organization)",
        ConfigScope::ClaudeAi => "claude.ai config",
    }
}

fn redact_mcp_issue(
    error: &str,
    config: &crate::services::mcp::types::ScopedMcpServerConfig,
) -> String {
    let error = if error.contains("connection closed") && error.contains("initialize response") {
        "CONNECTION_CLOSED: Connection closed".to_string()
    } else {
        error.to_string()
    };
    let error = config.url.as_deref().map_or_else(
        || error.clone(),
        |url| error.replace(url, "<redacted URL>"),
    );
    static URL_PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)https?://[^\s\])\}"'<>]+"#).expect("valid URL matcher")
    });
    static AUTH_PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(authorization|proxy-authorization|x-api-key|api[_-]?key|access[_-]?token|token|secret|password)\s*[:=]\s*[^\s,;)]+"#)
            .expect("valid auth matcher")
    });
    let redacted = URL_PATTERN.replace_all(&error, |capture: &regex::Captures<'_>| {
        let raw = &capture[0];
        let Ok(mut url) = url::Url::parse(raw) else {
            return "<redacted URL>".to_string();
        };
        let _ = url.set_username("");
        let _ = url.set_password(None);
        let has_path = url.path() != "/";
        url.set_path(if has_path { "/[redacted]" } else { "/" });
        if let Some(query) = url.query().map(str::to_owned) {
            let redacted_query = query
                .split('&')
                .map(|part| match part.split_once('=') {
                    Some((key, _)) => format!("{key}=REDACTED"),
                    None => format!("{part}=REDACTED"),
                })
                .collect::<Vec<_>>()
                .join("&");
            url.set_query(Some(&redacted_query));
        }
        url.set_fragment(None);
        url.to_string()
    });
    let bearer_pattern =
        regex::Regex::new(r"(?i)\bBearer\s+[^\s,;)]+").expect("valid bearer matcher");
    let mut redacted = bearer_pattern
        .replace_all(&redacted, "Bearer REDACTED")
        .into_owned();
    redacted = AUTH_PATTERN
        .replace_all(&redacted, "$1=REDACTED")
        .into_owned();
    for value in config
        .headers
        .values()
        .chain(config.env.values())
        .chain(config.auth_token.iter())
    {
        if !value.is_empty() {
            redacted = redacted.replace(value, "REDACTED");
        }
    }
    redacted
}

fn mcp_scope_removal_path(scope: crate::services::mcp::types::ConfigScope) -> Option<String> {
    use crate::services::mcp::types::ConfigScope;

    match scope {
        ConfigScope::Enterprise => Some(
            crate::services::mcp::utils::describe_mcp_config_file_path(scope),
        ),
        ConfigScope::Local | ConfigScope::Project | ConfigScope::User => None,
        ConfigScope::Dynamic | ConfigScope::Managed | ConfigScope::ClaudeAi => None,
    }
}

fn mcp_get_preflight_state(
    name: &str,
    config: &crate::services::mcp::types::ScopedMcpServerConfig,
    project_config: &crate::utils::config::ProjectConfig,
) -> Option<McpListState> {
    if config.scope == crate::services::mcp::types::ConfigScope::Project {
        return project_mcp_list_state(name);
    }
    crate::services::mcp::config::is_mcp_server_disabled_in_project_config(name, project_config)
        .then_some(McpListState::Disabled)
}

fn mcp_get_connection(
    runtime: &tokio::runtime::Runtime,
    name: &str,
    config: &crate::services::mcp::types::ScopedMcpServerConfig,
    project_config: &crate::utils::config::ProjectConfig,
) -> (McpListState, Option<String>) {
    if let Some(state) = mcp_get_preflight_state(name, config, project_config) {
        return (state, None);
    }

    let connection = runtime.block_on(crate::services::mcp::client::connect_to_server(
        name, config,
    ));
    let (state, issue) = match &connection {
        crate::services::mcp::types::McpServerConnection::Connected(_) => {
            (McpListState::Connected, None)
        }
        crate::services::mcp::types::McpServerConnection::Failed(failed) => (
            McpListState::Failed,
            failed
                .error
                .as_deref()
                .map(|error| redact_mcp_issue(error, config)),
        ),
        crate::services::mcp::types::McpServerConnection::NeedsAuth(_) => {
            (McpListState::NeedsAuth, None)
        }
        crate::services::mcp::types::McpServerConnection::Pending(_) => {
            (McpListState::Pending, None)
        }
        crate::services::mcp::types::McpServerConnection::Disabled(_) => {
            (McpListState::Disabled, None)
        }
    };
    if let crate::services::mcp::types::McpServerConnection::Connected(connected) = &connection {
        crate::services::mcp::client::cleanup_connection(&connected.client);
    }
    (state, issue)
}

fn print_mcp_get_details(
    name: &str,
    config: &crate::services::mcp::types::ScopedMcpServerConfig,
    state: McpListState,
    issue: Option<&str>,
) {
    use crate::services::mcp::types::Transport;

    println!("{name}:");
    println!("  Scope: {}", mcp_scope_label(config.scope));
    println!("  Status: {}", state.as_get_status());
    if let Some(issue) = issue {
        println!("  Issue: {issue}");
    }

    if config.transport == Transport::Stdio {
        println!("  Type: stdio");
        println!("  Command: {}", config.command.as_deref().unwrap_or(""));
        println!("  Args: {}", config.args.join(" "));
        println!("  Environment:");
        for (key, value) in &config.env {
            println!("    {key}={value}");
        }
    } else {
        println!("  Type: {}", config.transport.as_str());
        if let Some(url) = &config.url {
            println!("  URL: {url}");
        }
        if !config.headers.is_empty() {
            println!("  Headers:");
            for (key, value) in &config.headers {
                println!("    {key}: {value}");
            }
        }
        if let Some(oauth) = config.oauth.as_ref().and_then(serde_json::Value::as_object) {
            let mut oauth_details = Vec::new();
            if oauth.get("clientId").is_some() {
                oauth_details.push("client_id configured".to_string());
                if crate::services::mcp::auth::get_mcp_client_config(name, config)
                    .ok()
                    .flatten()
                    .is_some()
                {
                    oauth_details.push("client_secret configured".to_string());
                }
            }
            if let Some(callback_port) = oauth.get("callbackPort") {
                oauth_details.push(format!("callback_port {callback_port}"));
            }
            if !oauth_details.is_empty() {
                println!("  OAuth: {}", oauth_details.join(", "));
            }
        }
    }
    if let Some(timeout_ms) =
        crate::services::mcp::config::get_mcp_server_timeout_by_name_readonly(name)
    {
        let below_minimum = if timeout_ms < 1000 {
            " (ignored: below 1000ms minimum)"
        } else {
            ""
        };
        println!("  Timeout: {timeout_ms}ms{below_minimum}");
    }

    match config.scope {
        crate::services::mcp::types::ConfigScope::Local
        | crate::services::mcp::types::ConfigScope::Project
        | crate::services::mcp::types::ConfigScope::User => {
            println!();
            println!(
                "To remove this server, run: claude mcp remove {name} -s {}",
                config.scope.as_str()
            );
        }
        crate::services::mcp::types::ConfigScope::Enterprise => {
            if let Some(path) = mcp_scope_removal_path(config.scope) {
                println!();
                println!("To remove this server, edit {path}");
            }
        }
        crate::services::mcp::types::ConfigScope::Managed => {
            println!();
            println!(
                "This server is provided by your organization's managed settings and cannot be removed locally."
            );
        }
        crate::services::mcp::types::ConfigScope::Dynamic
        | crate::services::mcp::types::ConfigScope::ClaudeAi => {}
    }
}

fn run_mcp_get_cli(args: &[String]) -> anyhow::Result<()> {
    if let Some(flag) = args.iter().find(|arg| arg.starts_with('-')) {
        anyhow::bail!("error: unknown option '{flag}'");
    }
    // The official CLI takes the first positional as the name and ignores any
    // extra positionals; only a missing name is an error.
    let Some(name) = args.first() else {
        anyhow::bail!("error: missing required argument 'name'");
    };
    let name = name.as_str();

    let config =
        crate::services::mcp::config::get_mcp_config_by_name_readonly(name).ok_or_else(|| {
            anyhow::anyhow!("No MCP server named \"{name}\". Run `claude mcp add` to add one.")
        })?;
    let project_config = crate::utils::config::get_current_project_config();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    let (state, issue) = mcp_get_connection(&runtime, name, &config, &project_config);
    print_mcp_get_details(name, &config, state, issue.as_deref());
    Ok(())
}

fn run_mcp_remove_cli(args: &[String]) -> anyhow::Result<()> {
    let mut scope = None;
    let mut names = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "-s" || arg == "--scope" {
            let value = args.get(index + 1).ok_or_else(|| {
                anyhow::anyhow!("error: option '-s, --scope <scope>' argument missing")
            })?;
            scope = (!value.is_empty()).then_some(value.as_str());
            index += 2;
        } else if let Some(value) = arg.strip_prefix("--scope=") {
            scope = (!value.is_empty()).then_some(value);
            index += 1;
        } else if arg.starts_with('-') {
            anyhow::bail!("error: unknown option '{arg}'");
        } else {
            names.push(arg.as_str());
            index += 1;
        }
    }
    let Some(name) = names.first() else {
        anyhow::bail!("error: missing required argument 'name'");
    };

    let removed = crate::services::mcp::config::remove_mcp_server_config(name, scope)?;
    println!(
        "Removed MCP server \"{name}\" from {} config",
        removed.scope.as_str()
    );
    println!("File modified: {}", removed.path.display());
    Ok(())
}

fn run_mcp_reset_project_choices_cli(args: &[String]) -> anyhow::Result<()> {
    if let Some(option) = args.iter().find(|arg| arg.starts_with('-')) {
        anyhow::bail!("error: unknown option '{option}'");
    }

    let has_project_servers =
        crate::services::mcp_server_approval::reset_project_mcpjson_approval_choices()?;
    println!(
        "Project-scoped (.mcp.json) server approvals and rejections stored for this project have been reset."
    );
    if has_project_servers {
        println!("You will be prompted for approval next time you start Claude Code.");
    }
    Ok(())
}

fn run_mcp_list_cli(args: &[String]) -> anyhow::Result<()> {
    if let Some(flag) = args.iter().find(|arg| arg.starts_with('-')) {
        anyhow::bail!("error: unknown option '{flag}'");
    }
    if let Some(extra) = args.first() {
        anyhow::bail!("error: unexpected argument '{extra}'");
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    let rows = mcp_list_rows(&runtime)?;
    if rows.is_empty() {
        println!("No MCP servers configured. Use `cometix mcp add` to add a server.");
        return Ok(());
    }

    println!("Checking MCP server health…\n");
    let results = runtime.block_on(async {
        futures::future::join_all(rows.iter().map(|row| async move {
            if let Some(state) = row.state {
                return (row.name.clone(), row.config.clone(), state, None);
            }
            let connection =
                crate::services::mcp::client::connect_to_server(&row.name, &row.config).await;
            let (state, error) = match &connection {
                crate::services::mcp::types::McpServerConnection::Connected(connected) => {
                    crate::services::mcp::client::cleanup_connection(&connected.client);
                    (McpListState::Connected, None)
                }
                crate::services::mcp::types::McpServerConnection::Failed(failed) => (
                    McpListState::Failed,
                    failed
                        .error
                        .as_deref()
                        .map(|error| redact_mcp_issue(error, &row.config)),
                ),
                crate::services::mcp::types::McpServerConnection::NeedsAuth(_) => {
                    (McpListState::NeedsAuth, None)
                }
                crate::services::mcp::types::McpServerConnection::Pending(_) => {
                    (McpListState::Pending, None)
                }
                crate::services::mcp::types::McpServerConnection::Disabled(_) => {
                    (McpListState::Disabled, None)
                }
            };
            (row.name.clone(), row.config.clone(), state, error)
        }))
        .await
    });

    for (name, config, state, error) in results {
        let target = match config.transport {
            crate::services::mcp::types::Transport::Stdio => {
                let command = config.command.as_deref().unwrap_or("");
                let args = config.args.join(" ");
                if args.is_empty() {
                    command.to_string()
                } else {
                    format!("{command} {args}")
                }
            }
            _ => redact_list_url(config.url.as_deref().unwrap_or("")),
        };
        let mut line = format!("{name}: {target} - {}", state.as_get_status());
        if matches!(state, McpListState::Failed)
            && let Some(error) = error
        {
            line.push_str(&format!(" \u{2014} {error}"));
        }
        println!("{line}");
    }
    Ok(())
}

/// Redact credentials/query from an MCP server URL for `mcp list` display.
fn redact_list_url(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    if let Some(idx) = without_query.find("://") {
        let (scheme, rest) = without_query.split_at(idx + 3);
        let host = match rest.find('@') {
            Some(at) => &rest[at + 1..],
            None => rest,
        };
        format!("{scheme}{host}")
    } else {
        without_query.to_string()
    }
}

/// One of the server shapes `mcp add-json` accepts. Maps to the branches of
/// the official zod union (stdio / sse / http / ws).
#[derive(Clone, Copy, PartialEq, Eq)]
enum AddJsonKind {
    Stdio,
    Sse,
    Http,
    Ws,
}

impl AddJsonKind {
    fn label(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Sse => "sse",
            Self::Http => "http",
            Self::Ws => "ws",
        }
    }
}

/// The name zod gives a JSON value in "expected X, received Y" messages.
fn zod_received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

/// zod path formatting for an object key: `.key` for identifier-like keys,
/// `["key"]` otherwise.
fn zod_key(parent: &str, key: &str) -> String {
    let identifier = !key.is_empty()
        && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if identifier {
        format!("{parent}.{key}")
    } else {
        format!("{parent}[\"{key}\"]")
    }
}

/// An optional record of strings (`env`, `headers`). Only an absent key means
/// "no value"; `null` is a type error, as in zod. Returns the cleaned value
/// (keys in sorted order) when every entry is a string, plus the issue text
/// for every bad entry.
fn string_record(
    object: &serde_json::Map<String, Value>,
    parent: &'static str,
    key: &'static str,
) -> (Option<Value>, Vec<String>) {
    let mut issues = Vec::new();
    match object.get(key) {
        None => (None, issues),
        Some(Value::Object(entries)) => {
            let mut sorted: Vec<(&String, &Value)> = entries.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            let mut clean = serde_json::Map::new();
            for (name, value) in sorted {
                match value {
                    Value::String(_) => {
                        clean.insert(name.clone(), value.clone());
                    }
                    other => issues.push(format!(
                        "{}: expected string, received {}",
                        zod_key(parent, name),
                        zod_received(Some(other))
                    )),
                }
            }
            if issues.is_empty() {
                (Some(Value::Object(clean)), issues)
            } else {
                (None, issues)
            }
        }
        Some(other) => {
            issues.push(format!(
                "{key}: expected record, received {}",
                zod_received(Some(other))
            ));
            (None, issues)
        }
    }
}

/// Maps to: the official `mcp add-json` zod schema. Validates the parsed
/// server and returns the normalized value the official command stores: known
/// keys only, `args` defaulted to `[]`, `streamable-http` stored as `http`.
/// Errors reproduce the official `Invalid configuration: …` messages.
fn validate_and_normalize_add_json(server: &Value) -> anyhow::Result<(Value, AddJsonKind)> {
    let Some(object) = server.as_object() else {
        anyhow::bail!(
            "Invalid configuration: not a JSON object. Check its quotes, commas and braces."
        );
    };
    let unknown_type = || -> anyhow::Error {
        anyhow::anyhow!(
            "Invalid configuration: unknown \"type\". Use \"stdio\", \"sse\", \"http\" (or \"streamable-http\") or \"ws\"."
        )
    };
    let kind = match object.get("type") {
        Some(Value::String(kind)) => match kind.as_str() {
            "stdio" => AddJsonKind::Stdio,
            "sse" => AddJsonKind::Sse,
            "http" | "streamable-http" => AddJsonKind::Http,
            "ws" => AddJsonKind::Ws,
            _ => return Err(unknown_type()),
        },
        Some(_) => return Err(unknown_type()),
        None => {
            if object.contains_key("command") {
                AddJsonKind::Stdio
            } else if object.contains_key("url") {
                anyhow::bail!(
                    "Invalid configuration: it has a \"url\" but no \"type\". Add \"type\": \"http\" (or \"sse\" / \"ws\")."
                );
            } else {
                anyhow::bail!(
                    "Invalid configuration: it needs a \"command\" for a local server, or a \"type\" and a \"url\" for a remote one."
                );
            }
        }
    };

    let mut issues: Vec<String> = Vec::new();
    let mut out = serde_json::Map::new();

    if kind == AddJsonKind::Stdio {
        match object.get("command") {
            Some(value @ Value::String(_)) => {
                out.insert("command".to_string(), value.clone());
            }
            other => issues.push(format!(
                "command: expected string, received {}",
                zod_received(other)
            )),
        }
        match object.get("args") {
            None => {
                out.insert("args".to_string(), Value::Array(Vec::new()));
            }
            Some(Value::Array(items)) => {
                for (index, item) in items.iter().enumerate() {
                    if !item.is_string() {
                        issues.push(format!(
                            "args.{index}: expected string, received {}",
                            zod_received(Some(item))
                        ));
                    }
                }
                out.insert("args".to_string(), Value::Array(items.clone()));
            }
            other => issues.push(format!(
                "args: expected array, received {}",
                zod_received(other)
            )),
        }
        match string_record(object, "env", "env") {
            (Some(env), issues_so_far) if issues_so_far.is_empty() => {
                out.insert("env".to_string(), env);
            }
            (_, record_issues) => issues.extend(record_issues),
        }
    } else {
        match object.get("url") {
            Some(value @ Value::String(_)) => {
                out.insert("url".to_string(), value.clone());
            }
            other => issues.push(format!("url: expected string, received {}", zod_received(other))),
        }
        match string_record(object, "headers", "headers") {
            (Some(headers), issues_so_far) if issues_so_far.is_empty() => {
                out.insert("headers".to_string(), headers);
            }
            (_, record_issues) => issues.extend(record_issues),
        }
        // The ws schema carries no `oauth`: an `oauth` block is dropped.
        match object.get("oauth") {
            _ if kind == AddJsonKind::Ws => {}
            None => {}
            Some(Value::Object(oauth)) => {
                let mut clean = serde_json::Map::new();
                // Known keys, in the port's schema order.
                for (key, check) in [
                    ("clientId", 0),
                    ("callbackPort", 1),
                    ("authServerMetadataUrl", 0),
                    ("scopes", 0),
                    ("xaa", 2),
                ] {
                    let Some(value) = oauth.get(key) else {
                        continue;
                    };
                    let (expected, valid) = match check {
                        0 => ("string", value.is_string()),
                        1 => ("number", value.is_number()),
                        _ => ("boolean", value.is_boolean()),
                    };
                    if valid {
                        clean.insert(key.to_string(), value.clone());
                    } else {
                        issues.push(format!(
                            "oauth.{key}: expected {expected}, received {}",
                            zod_received(Some(value))
                        ));
                    }
                }
                // An explicitly given `oauth` object is kept even when empty.
                out.insert("oauth".to_string(), Value::Object(clean));
            }
            Some(other) => issues.push(format!(
                "oauth: expected object, received {}",
                zod_received(Some(other))
            )),
        }
    }
    match object.get("timeout") {
        None => {}
        Some(Value::Number(number)) => {
            // `z.number().int().positive()`: a non-integer reports "expected
            // int", an integer outside the range reports "Too small".
            let is_integer = number.is_i64() || number.is_u64()
                || number.as_f64().is_some_and(|value| value.fract() == 0.0);
            if !is_integer {
                issues.push("timeout: expected int, received number".to_string());
            } else if number.as_f64().is_some_and(|value| value <= 0.0) {
                issues.push("timeout: Too small: expected number to be >0".to_string());
            } else {
                // JSON has no int/float split: an integral float is stored as
                // an integer (`2.0` -> `2`), matching the official output.
                let value = match number.as_i64() {
                    Some(integer) => Value::Number(integer.into()),
                    None => match number.as_u64() {
                        Some(integer) => Value::Number(integer.into()),
                        None => Value::Number(
                            serde_json::Number::from(number.as_f64().unwrap_or_default() as i64),
                        ),
                    },
                };
                out.insert("timeout".to_string(), value);
            }
        }
        Some(other) => issues.push(format!(
            "timeout: expected number, received {}",
            zod_received(Some(other))
        )),
    }

    if !issues.is_empty() {
        anyhow::bail!("Invalid configuration: {}", issues.join(", "));
    }

    if kind != AddJsonKind::Stdio || object.contains_key("type") {
        out.insert("type".to_string(), Value::String(kind.label().to_string()));
    }
    // Official key order: type, then the branch fields, then timeout.
    let mut ordered = serde_json::Map::new();
    for key in [
        "type",
        "command",
        "args",
        "env",
        "url",
        "headers",
        "oauth",
        "timeout",
    ] {
        if let Some(value) = out.remove(key) {
            ordered.insert(key.to_string(), value);
        }
    }
    Ok((Value::Object(ordered), kind))
}

fn run_mcp_add_json_cli(
    args: &[String],
) -> anyhow::Result<(String, &'static str, &'static str)> {
    let mut scope = crate::services::mcp::types::ConfigScope::Local;
    let mut positional = Vec::new();
    let mut client_secret_requested = false;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "-s" || arg == "--scope" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| anyhow::anyhow!("missing value for {arg}"))?;
            scope = parse_mcp_add_json_scope(value)?;
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--scope=") {
            scope = parse_mcp_add_json_scope(value)?;
            index += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("-s=") {
            scope = parse_mcp_add_json_scope(value)?;
            index += 1;
            continue;
        }
        if arg == "--client-secret" {
            client_secret_requested = true;
            index += 1;
            continue;
        }
        if arg != "-" && arg.starts_with('-') {
            anyhow::bail!("unknown option '{arg}'");
        }
        positional.push(arg.clone());
        index += 1;
    }

    // The official CLI takes the first two positionals (name, json) and ignores
    // extras; report the specific missing argument.
    if positional.is_empty() {
        anyhow::bail!("error: missing required argument 'name'");
    }
    if positional.len() < 2 {
        anyhow::bail!("error: missing required argument 'json'");
    }
    let name = positional.remove(0);
    let payload = positional.remove(0);
    let (server, kind) = validate_and_normalize_add_json(&read_mcp_add_json_payload(&payload)?)?;
    // `--client-secret` only applies to remote servers that declare an OAuth
    // client id; elsewhere it is ignored. The secret is resolved before the
    // server is written, so a non-TTY run without one fails cleanly.
    let needs_secret = client_secret_requested
        && kind != AddJsonKind::Stdio
        && server["oauth"]["clientId"].is_string();
    let client_secret = if needs_secret {
        read_mcp_client_secret()?
    } else {
        None
    };
    crate::services::mcp::config::add_mcp_server_config(&name, &server, scope)?;
    if let Some(secret) = client_secret {
        save_client_secret_for(&name, scope, &secret);
    }
    Ok((name, scope.as_str(), kind.label()))
}

/// Store an OAuth client secret for a just-added server in the given scope.
fn save_client_secret_for(name: &str, scope: crate::services::mcp::types::ConfigScope, secret: &str) {
    let global_config = crate::utils::config::load_global_config();
    let project_config = crate::utils::config::get_current_project_config();
    if let Some(config) = crate::services::mcp::config::get_mcp_configs_by_scope_readonly(
        scope,
        &global_config,
        &project_config,
    )
    .servers
    .get(name)
    {
        let _ = crate::services::mcp::auth::save_mcp_client_secret(name, &config, secret);
    }
}

/// Detect a WSL runtime. CC only supports Desktop import on macOS and WSL;
/// native Windows and plain Linux must be rejected with the official message.
fn is_wsl_runtime() -> bool {
    std::fs::read_to_string("/proc/version")
        .map(|version| version.to_ascii_lowercase().contains("microsoft"))
        .unwrap_or(false)
        || std::env::var_os("WSL_DISTRO_NAME").is_some()
}

/// Maps to CC `mcpAddFromDesktopHandler`'s WSL path derivation from the
/// Windows-side `%USERPROFILE%` (e.g. `C:\Users\me` -> `/mnt/c/Users/me`).
fn wsl_desktop_config_path(user_profile: &str) -> Option<std::path::PathBuf> {
    let unix = user_profile.replace('\\', "/");
    let bytes = unix.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = bytes[0].to_ascii_lowercase() as char;
        Some(std::path::PathBuf::from(format!(
            "/mnt/{drive}{}/AppData/Roaming/Claude/claude_desktop_config.json",
            &unix[2..]
        )))
    } else {
        None
    }
}

/// Resolve the Claude Desktop config file for the current platform.
fn claude_desktop_config_path() -> anyhow::Result<std::path::PathBuf> {
    if cfg!(target_os = "macos") {
        let home = std::env::var("HOME").unwrap_or_default();
        return Ok(std::path::PathBuf::from(home)
            .join("Library/Application Support/Claude/claude_desktop_config.json"));
    }
    if is_wsl_runtime() {
        if let Ok(profile) = std::env::var("USERPROFILE")
            && let Some(path) = wsl_desktop_config_path(&profile)
            && path.is_file()
        {
            return Ok(path);
        }
        if let Ok(entries) = std::fs::read_dir("/mnt/c/Users") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if matches!(name.as_ref(), "Public" | "Default" | "Default User" | "All Users") {
                    continue;
                }
                let path = std::path::PathBuf::from(format!(
                    "/mnt/c/Users/{name}/AppData/Roaming/Claude/claude_desktop_config.json"
                ));
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        anyhow::bail!(
            "Could not find Claude Desktop config file in Windows. Make sure Claude Desktop is installed on Windows."
        );
    }
    anyhow::bail!(
        "Unsupported platform - Claude Desktop integration only works on macOS and WSL."
    );
}

/// Read the `mcpServers` object out of a Claude Desktop config, in a stable
/// order so the CLI output and collision suffixes are deterministic.
fn desktop_mcp_servers(config: &Value) -> anyhow::Result<Vec<(String, Value)>> {
    let Some(servers) = config.get("mcpServers").and_then(Value::as_object) else {
        anyhow::bail!(
            "Failed to read existing MCP configs for Desktop import: missing mcpServers object"
        );
    };
    let mut result = servers
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Vec<_>>();
    result.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(result)
}

/// Import every selected Desktop server, assigning numbered suffixes to
/// collisions. Reuses the same final-name logic as the interactive dialog.
fn import_desktop_mcp_servers(
    servers: &[(String, Value)],
    existing_names: &[String],
    scope: crate::services::mcp::types::ConfigScope,
) -> anyhow::Result<Vec<String>> {
    use crate::components::mcp_server_desktop_import_dialog::mcp_desktop_import_final_name;
    let mut occupied = existing_names.to_vec();
    let mut final_names = Vec::with_capacity(servers.len());
    for (name, value) in servers {
        let final_name = mcp_desktop_import_final_name(name, &occupied);
        crate::services::mcp::config::add_mcp_server_config(&final_name, value, scope)?;
        occupied.push(final_name.clone());
        final_names.push(final_name);
    }
    Ok(final_names)
}

fn parse_desktop_import_scope_value(
    value: &str,
) -> anyhow::Result<crate::services::mcp::types::ConfigScope> {
    use crate::services::mcp::types::ConfigScope;
    match value {
        "local" => Ok(ConfigScope::Local),
        "user" => Ok(ConfigScope::User),
        "project" => Ok(ConfigScope::Project),
        _ => anyhow::bail!(
            "error: option '-s, --scope <scope>' argument '{value}' is not one of 'local', 'user', 'project'"
        ),
    }
}

fn parse_desktop_import_scope(
    args: &[String],
) -> anyhow::Result<crate::services::mcp::types::ConfigScope> {
    use crate::services::mcp::types::ConfigScope;
    let mut scope = ConfigScope::Local;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "-s" || arg == "--scope" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| anyhow::anyhow!("error: option '-s, --scope <scope>' argument missing"))?;
            scope = parse_desktop_import_scope_value(value)?;
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--scope=").or_else(|| arg.strip_prefix("-s=")) {
            scope = parse_desktop_import_scope_value(value)?;
            index += 1;
            continue;
        }
        anyhow::bail!("error: unknown option '{arg}'");
    }
    Ok(scope)
}

fn desktop_import_scope_label(
    scope: crate::services::mcp::types::ConfigScope,
) -> crate::components::mcp_server_desktop_import_dialog::McpConfigScope {
    use crate::components::mcp_server_desktop_import_dialog::McpConfigScope;
    use crate::services::mcp::types::ConfigScope;
    match scope {
        ConfigScope::User => McpConfigScope::User,
        ConfigScope::Project => McpConfigScope::Project,
        _ => McpConfigScope::Local,
    }
}

/// Maps to CC `mcpAddFromDesktopHandler`. The official shell command opens an
/// interactive multi-select dialog; the headless CLI path imports the servers
/// found in Claude Desktop's config directly and reports the result on stdout.
fn run_mcp_add_from_claude_desktop_cli(args: &[String]) -> anyhow::Result<()> {
    use crate::components::mcp_server_desktop_import_dialog::mcp_desktop_import_success_message;
    let scope = parse_desktop_import_scope(args)?;
    let path = claude_desktop_config_path()?;
    let text = std::fs::read_to_string(&path).map_err(|error| {
        anyhow::anyhow!("Failed to read existing MCP configs for Desktop import: {error}")
    })?;
    let config: Value = serde_json::from_str(&text).map_err(|error| {
        anyhow::anyhow!("Failed to read existing MCP configs for Desktop import: {error}")
    })?;
    let servers = desktop_mcp_servers(&config)?;
    if servers.is_empty() {
        println!("No MCP servers were found in Claude Desktop config.");
        return Ok(());
    }
    let global_config = crate::utils::config::load_global_config();
    let project_config = crate::utils::config::get_current_project_config();
    let existing = crate::services::mcp::config::all_configured_mcp_servers_readonly(
        &global_config,
        &project_config,
    )
    .keys()
    .cloned()
    .collect::<Vec<_>>();
    let final_names = import_desktop_mcp_servers(&servers, &existing, scope)?;
    println!(
        "{}",
        mcp_desktop_import_success_message(
            final_names.len(),
            desktop_import_scope_label(scope),
        )
    );
    for ((original, _), final_name) in servers.iter().zip(final_names.iter()) {
        if original != final_name {
            println!("Imported '{original}' as '{final_name}' (a server with that name already exists).");
        }
    }
    Ok(())
}

fn run_mcp_logout_cli(args: &[String]) -> anyhow::Result<()> {
    let mut name = None;
    for arg in args {
        if arg.starts_with('-') {
            anyhow::bail!("error: unknown option '{arg}'");
        }
        if name.replace(arg.as_str()).is_some() {
            anyhow::bail!("error: unexpected argument '{arg}'");
        }
    }
    let Some(name) = name else {
        anyhow::bail!("error: missing required argument 'name'");
    };
    let config = crate::services::mcp::config::get_mcp_config_by_name_readonly(name)
        .ok_or_else(|| mcp_cli_missing_server_error(name))?;
    if !matches!(
        config.transport,
        crate::services::mcp::types::Transport::Http | crate::services::mcp::types::Transport::Sse
    ) {
        anyhow::bail!(
            "\"{name}\" doesn't support OAuth logout — it's only available for HTTP and SSE servers."
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    runtime.block_on(crate::services::mcp::auth::revoke_server_tokens(
        name, &config, false,
    ))?;
    println!("Signed out of \"{name}\". Run `claude mcp login {name}` to authenticate again.");
    Ok(())
}

fn run_mcp_login_cli(args: &[String]) -> anyhow::Result<()> {
    let mut name = None;
    let mut no_browser = false;
    for arg in args {
        if arg == "--no-browser" {
            no_browser = true;
            continue;
        }
        if arg.starts_with('-') {
            anyhow::bail!("error: unknown option '{arg}'");
        }
        if name.replace(arg.as_str()).is_some() {
            anyhow::bail!("error: unexpected argument '{arg}'");
        }
    }
    let Some(name) = name else {
        anyhow::bail!("error: missing required argument 'name'");
    };
    let config = crate::services::mcp::config::get_mcp_config_by_name_readonly(name)
        .ok_or_else(|| mcp_cli_missing_server_error(name))?;
    if !matches!(
        config.transport,
        crate::services::mcp::types::Transport::Http | crate::services::mcp::types::Transport::Sse
    ) {
        anyhow::bail!(
            "\"{name}\" doesn't support OAuth login — it's only available for HTTP and SSE servers."
        );
    }
    println!("Starting authentication for \"{name}\"…");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    let name_for_url = name.to_string();
    let options = crate::services::mcp::auth::McpOAuthFlowOptions {
        skip_browser_open: no_browser,
        on_authorization_url: Some(std::sync::Arc::new(move |url| {
            println!("Authorization URL for \"{name_for_url}\": {url}");
        })),
        on_waiting_for_callback: Some(std::sync::Arc::new(|submit| {
            println!("Paste the redirect URL here:");
            std::thread::spawn(move || {
                let mut line = String::new();
                if std::io::stdin().lock().read_line(&mut line).is_ok() {
                    submit.submit(line);
                }
            });
        })),
        ..Default::default()
    };
    let result = runtime.block_on(crate::services::mcp::auth::perform_mcp_oauth_flow(
        name, &config, options,
    ))?;
    if result.access_token_saved {
        println!("Successfully authenticated with \"{name}\".");
    }
    Ok(())
}

fn mcp_cli_missing_server_error(name: &str) -> anyhow::Error {
    let global = crate::utils::config::load_global_config();
    let project = crate::utils::config::get_current_project_config();
    let mut names =
        crate::services::mcp::config::all_configured_mcp_servers_readonly(&global, &project)
            .keys()
            .cloned()
            .collect::<Vec<_>>();
    names.sort();
    if names.is_empty() {
        anyhow::anyhow!("No MCP server named \"{name}\". Run `claude mcp add` to add one.")
    } else {
        anyhow::anyhow!(
            "No MCP server named \"{name}\". Configured servers: {}",
            names.join(", ")
        )
    }
}

fn run_mcp_add_cli(args: &[String]) -> anyhow::Result<()> {
    let mut scope = crate::services::mcp::types::ConfigScope::Local;
    let mut transport = "stdio".to_string();
    let mut env = serde_json::Map::new();
    let mut headers = serde_json::Map::new();
    let mut client_id = None;
    let mut client_secret_requested = false;
    let mut callback_port = None;
    let mut positional = Vec::new();
    let mut after_separator = false;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if after_separator {
            positional.push(arg.clone());
            index += 1;
            continue;
        }
        if arg == "--" {
            after_separator = true;
            index += 1;
            continue;
        }
        if arg == "-s" || arg == "--scope" {
            let value = args.get(index + 1).ok_or_else(|| {
                anyhow::anyhow!("error: option '-s, --scope <scope>' argument missing")
            })?;
            scope = parse_mcp_add_scope(value)?;
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--scope=") {
            scope = parse_mcp_add_scope(value)?;
            index += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("-s=") {
            scope = parse_mcp_add_scope(value)?;
            index += 1;
            continue;
        }
        if arg == "-t" || arg == "--transport" {
            let value = args.get(index + 1).ok_or_else(|| {
                anyhow::anyhow!("error: option '-t, --transport <transport>' argument missing")
            })?;
            transport = parse_mcp_add_transport(value)?;
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--transport=") {
            transport = parse_mcp_add_transport(value)?;
            index += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("-t=") {
            transport = parse_mcp_add_transport(value)?;
            index += 1;
            continue;
        }
        if arg == "-e" || arg == "--env" {
            let start = index + 1;
            index += 1;
            while index < args.len() && !args[index].starts_with('-') {
                let value = &args[index];
                let (key, value) = value.split_once('=').ok_or_else(|| {
                    anyhow::anyhow!(
                        "Invalid environment variable format: {value}, environment variables should be added as: -e KEY1=value1 -e KEY2=value2"
                    )
                })?;
                if key.is_empty() {
                    anyhow::bail!(
                        "Invalid environment variable format: {value}, environment variables should be added as: -e KEY1=value1 -e KEY2=value2"
                    );
                }
                env.insert(key.to_string(), Value::String(value.to_string()));
                index += 1;
            }
            if index == start {
                anyhow::bail!("error: option '-e, --env <env...>' argument missing");
            }
            continue;
        }
        if arg == "-H" || arg == "--header" {
            let start = index + 1;
            index += 1;
            while index < args.len() && !args[index].starts_with('-') {
                let value = &args[index];
                let (key, value) = value.split_once(':').ok_or_else(|| {
                    anyhow::anyhow!(
                        "Invalid header format: \"{value}\". Expected format: \"Header-Name: value\""
                    )
                })?;
                let key = key.trim();
                if key.is_empty() {
                    anyhow::bail!("Invalid header: \"{value}\". Header name cannot be empty.");
                }
                headers.insert(key.to_string(), Value::String(value.trim().to_string()));
                index += 1;
            }
            if index == start {
                anyhow::bail!("error: option '-H, --header <header...>' argument missing");
            }
            continue;
        }
        if arg == "--client-id" {
            client_id = Some(
                args.get(index + 1)
                    .ok_or_else(|| {
                        anyhow::anyhow!("error: option '--client-id <clientId>' argument missing")
                    })?
                    .clone(),
            );
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--client-id=") {
            client_id = Some(value.to_string());
            index += 1;
            continue;
        }
        if arg == "--client-secret" {
            client_secret_requested = true;
            index += 1;
            continue;
        }
        if arg == "--callback-port" {
            let value = args.get(index + 1).ok_or_else(|| {
                anyhow::anyhow!("error: option '--callback-port <port>' argument missing")
            })?;
            callback_port = Some(parse_mcp_callback_port(value)?);
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--callback-port=") {
            callback_port = Some(parse_mcp_callback_port(value)?);
            index += 1;
            continue;
        }
        if arg.starts_with('-') {
            anyhow::bail!("error: unknown option '{arg}'");
        }
        positional.push(arg.clone());
        index += 1;
    }

    let Some(name) = positional.first() else {
        anyhow::bail!("error: missing required argument 'name'");
    };
    let Some(command_or_url) = positional.get(1) else {
        anyhow::bail!("error: missing required argument 'commandOrUrl'");
    };
    let command_args = positional[2..].to_vec();

    if transport == "stdio"
        && (client_id.is_some() || client_secret_requested || callback_port.is_some())
    {
        eprintln!(
            "Warning: --client-id, --client-secret, --callback-port, and --xaa only work with HTTP/SSE servers and are ignored for stdio."
        );
    }

    let oauth_client_id_was_supplied = client_id.is_some();
    let mut server = serde_json::Map::new();
    server.insert("type".to_string(), Value::String(transport.clone()));
    if transport == "stdio" {
        server.insert("command".to_string(), Value::String(command_or_url.clone()));
        server.insert(
            "args".to_string(),
            Value::Array(command_args.iter().cloned().map(Value::String).collect()),
        );
        server.insert("env".to_string(), Value::Object(env));
    } else {
        server.insert("url".to_string(), Value::String(command_or_url.clone()));
        if !headers.is_empty() {
            server.insert("headers".to_string(), Value::Object(headers.clone()));
        }
        if client_id.is_some() || callback_port.is_some() {
            let mut oauth = serde_json::Map::new();
            if let Some(client_id) = client_id.as_ref() {
                oauth.insert("clientId".to_string(), Value::String(client_id.clone()));
            }
            if let Some(callback_port) = callback_port {
                oauth.insert(
                    "callbackPort".to_string(),
                    Value::Number(serde_json::Number::from(callback_port)),
                );
            }
            server.insert("oauth".to_string(), Value::Object(oauth));
        }
    }

    let server = Value::Object(server);
    // `--client-secret` applies to HTTP/SSE servers with a `--client-id`. The
    // secret is resolved before the server is written so that a non-TTY run
    // without `MCP_CLIENT_SECRET` fails without leaving a half-configured
    // server behind (official behavior).
    let needs_client_secret =
        client_secret_requested && oauth_client_id_was_supplied && transport != "stdio";
    let client_secret = if needs_client_secret {
        read_mcp_client_secret()?
    } else {
        None
    };
    crate::services::mcp::config::add_mcp_server_config(name, &server, scope)?;

    if let Some(secret) = client_secret {
        save_client_secret_for(name, scope, &secret);
    }

    let transport_label = match transport.as_str() {
        "stdio" => "stdio",
        "sse" => "SSE",
        "http" => "HTTP",
        _ => unreachable!(),
    };
    if transport == "stdio" {
        println!(
            "Added {transport_label} MCP server {name} with command: {} {} to {} config",
            command_or_url,
            command_args.join(" "),
            scope.as_str()
        );
    } else {
        println!(
            "Added {transport_label} MCP server {name} with URL: {command_or_url} to {} config",
            scope.as_str()
        );
        if !headers.is_empty() {
            let redacted = headers
                .iter()
                .map(|(key, value)| {
                    let value = value.as_str().unwrap_or_default();
                    let display = if is_sensitive_mcp_add_header(key) {
                        "[REDACTED]"
                    } else {
                        value
                    };
                    (key.clone(), Value::String(display.to_string()))
                })
                .collect::<serde_json::Map<_, _>>();
            println!(
                "Headers: {}",
                serde_json::to_string_pretty(&Value::Object(redacted))?
            );
        }
    }
    let path = match scope {
        crate::services::mcp::types::ConfigScope::Project => {
            crate::bootstrap::state::get_original_cwd().join(".mcp.json")
        }
        crate::services::mcp::types::ConfigScope::Local
        | crate::services::mcp::types::ConfigScope::User => {
            crate::utils::env::get_global_claude_file()
        }
        _ => unreachable!(),
    };
    // Windows canonical paths carry a `\\?\` verbatim prefix that the official
    // output never shows.
    let display_path = path.to_string_lossy();
    let display_path = display_path.strip_prefix(r"\\?\").unwrap_or(&display_path);
    if scope == crate::services::mcp::types::ConfigScope::Local {
        let project = crate::utils::config::normalize_project_path(
            &crate::utils::config::get_project_path_for_config().to_string_lossy(),
        );
        let project = project.strip_prefix("//?/").unwrap_or(&project).to_string();
        println!("File modified: {display_path} [project: {project}]");
    } else {
        println!("File modified: {display_path}");
    }
    Ok(())
}

fn parse_mcp_add_scope(value: &str) -> anyhow::Result<crate::services::mcp::types::ConfigScope> {
    match value {
        "local" => Ok(crate::services::mcp::types::ConfigScope::Local),
        "user" => Ok(crate::services::mcp::types::ConfigScope::User),
        "project" => Ok(crate::services::mcp::types::ConfigScope::Project),
        "dynamic" | "enterprise" | "claudeai" | "managed" | "agent" => {
            anyhow::bail!("Cannot add MCP server to scope: {value}")
        }
        _ => anyhow::bail!(
            "Invalid scope: {value}. Must be one of: local, user, project, dynamic, enterprise, claudeai, managed, agent"
        ),
    }
}

fn parse_mcp_add_transport(value: &str) -> anyhow::Result<String> {
    match value {
        "stdio" | "sse" | "http" => Ok(value.to_string()),
        "streamable-http" => Ok("http".to_string()),
        _ => anyhow::bail!(
            "Invalid transport type: {value}. Must be one of: stdio, sse, http (or streamable-http)"
        ),
    }
}

fn parse_mcp_callback_port(value: &str) -> anyhow::Result<u16> {
    let port = value.parse::<u16>().ok();
    if let Some(port) = port.filter(|port| *port > 0) {
        Ok(port)
    } else {
        anyhow::bail!("Error: --callback-port must be a whole number from 1 to 65535")
    }
}

fn read_mcp_client_secret() -> anyhow::Result<Option<String>> {
    if let Some(secret) = std::env::var("MCP_CLIENT_SECRET")
        .ok()
        .filter(|secret| !secret.trim().is_empty())
    {
        return Ok(Some(secret));
    }
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        anyhow::bail!(
            "No TTY available to prompt for client secret. Set MCP_CLIENT_SECRET env var instead."
        );
    }
    print!("Enter OAuth client secret: ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let mut secret = String::new();
    stdin.read_line(&mut secret)?;
    let secret = secret.trim_end_matches(['\r', '\n']).to_string();
    Ok((!secret.trim().is_empty()).then_some(secret))
}

fn is_sensitive_mcp_add_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("authorization")
        || name.contains("api-key")
        || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
}

fn parse_mcp_add_json_scope(
    value: &str,
) -> anyhow::Result<crate::services::mcp::types::ConfigScope> {
    match value {
        "local" => Ok(crate::services::mcp::types::ConfigScope::Local),
        "user" => Ok(crate::services::mcp::types::ConfigScope::User),
        "project" => Ok(crate::services::mcp::types::ConfigScope::Project),
        _ => anyhow::bail!("invalid scope '{value}'; expected local, user, or project"),
    }
}

fn read_mcp_add_json_payload(payload: &str) -> anyhow::Result<Value> {
    let text = if payload == "-" {
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            anyhow::bail!("There is no JSON on stdin. Pipe it in, or pass it as the argument.");
        }
        let mut bytes = Vec::new();
        stdin
            .take((MCP_ADD_JSON_MAX_STDIN_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MCP_ADD_JSON_MAX_STDIN_BYTES {
            anyhow::bail!("The JSON on stdin is over the limit of 1 MiB.");
        }
        String::from_utf8(bytes)
            .map_err(|_| anyhow::anyhow!("The JSON on stdin must be valid UTF-8"))?
    } else {
        payload.to_string()
    };

    if text.trim().is_empty() {
        anyhow::bail!("There is no JSON on stdin. Pipe it in, or pass it as the argument.");
    }
    let value = serde_json::from_str::<Value>(&text).map_err(|_| {
        anyhow::anyhow!(
            "Invalid configuration: not a JSON object. Check its quotes, commas and braces."
        )
    })?;
    if !value.is_object() {
        anyhow::bail!(
            "Invalid configuration: not a JSON object. Check its quotes, commas and braces."
        );
    }
    Ok(value)
}

fn cli_error(message: impl Into<String>) -> anyhow::Error {
    anyhow::anyhow!(message.into())
}

fn option_value(args: &[String], flag: &str) -> Option<String> {
    let prefix = format!("{flag}=");
    for (index, arg) in args.iter().enumerate() {
        if let Some(value) = arg.strip_prefix(&prefix) {
            return Some(value.to_string());
        }
        if arg == flag {
            return args.get(index + 1).cloned();
        }
    }
    None
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}

fn validate_setup_issuer(issuer: &str) -> anyhow::Result<()> {
    let trimmed = issuer.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        cli_error(format!(
            "Error: --issuer must be a valid URL (got \"{issuer}\")"
        ))
    })?;
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if scheme.is_empty() || host.is_empty() || host.contains(char::is_whitespace) {
        return Err(cli_error(format!(
            "Error: --issuer must be a valid URL (got \"{issuer}\")"
        )));
    }
    let host_no_port = if let Some(stripped) = host.strip_prefix('[') {
        stripped
            .find(']')
            .map(|end| &stripped[..end])
            .unwrap_or(stripped)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    let loopback_http = scheme == "http"
        && matches!(
            host_no_port.to_ascii_lowercase().as_str(),
            "localhost" | "127.0.0.1" | "::1"
        );
    if scheme != "https" && !loopback_http {
        return Err(cli_error(format!(
            "Error: --issuer must use https:// (got \"{scheme}://{host}\")"
        )));
    }
    Ok(())
}

fn user_settings_path() -> anyhow::Result<std::path::PathBuf> {
    get_settings_file_path_for_source(SettingSource::User)
        .ok_or_else(|| anyhow::anyhow!("user settings path is unavailable"))
}

fn read_user_settings_value() -> anyhow::Result<Value> {
    let path = user_settings_path()?;
    match std::fs::read_to_string(&path) {
        Ok(content) => Ok(serde_json::from_str::<Value>(&content)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(error) => Err(error.into()),
    }
}

fn write_user_settings_value(value: &Value) -> anyhow::Result<()> {
    let path = user_settings_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(value)?)?;
    Ok(())
}

fn update_user_xaa_idp(
    settings: Option<crate::utils::settings::types::XaaIdpSettings>,
) -> anyhow::Result<()> {
    // Maps to: CC `updateSettingsForSource('userSettings', { xaaIdp: ... })`.
    let mut value = read_user_settings_value()?;
    if !value.is_object() {
        value = serde_json::json!({});
    }
    let object = value.as_object_mut().expect("object checked above");
    if let Some(settings) = settings {
        let mut xaa = serde_json::Map::new();
        xaa.insert("issuer".to_string(), Value::String(settings.issuer));
        xaa.insert("clientId".to_string(), Value::String(settings.client_id));
        if let Some(port) = settings.callback_port {
            xaa.insert(
                "callbackPort".to_string(),
                Value::Number(serde_json::Number::from(port)),
            );
        }
        object.insert("xaaIdp".to_string(), Value::Object(xaa));
    } else {
        object.remove("xaaIdp");
    }
    write_user_settings_value(&value)
}

fn parse_callback_port(args: &[String]) -> anyhow::Result<Option<u16>> {
    let Some(raw) = option_value(args, "--callback-port") else {
        return Ok(None);
    };
    raw.parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .map(Some)
        .ok_or_else(|| cli_error("Error: --callback-port must be a positive integer"))
}

fn format_iso_millis(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn run_xaa_setup(args: &[String]) -> anyhow::Result<()> {
    let issuer = option_value(args, "--issuer")
        .ok_or_else(|| cli_error("Error: missing required option '--issuer <url>'"))?;
    let client_id = option_value(args, "--client-id")
        .ok_or_else(|| cli_error("Error: missing required option '--client-id <id>'"))?;
    validate_setup_issuer(&issuer)?;
    let callback_port = parse_callback_port(args)?;
    let secret = if has_flag(args, "--client-secret") {
        Some(
            crate::utils::process_env::var("MCP_XAA_IDP_CLIENT_SECRET")
                .truthy()
                .ok_or_else(|| {
                    cli_error("Error: --client-secret requires MCP_XAA_IDP_CLIENT_SECRET env var")
                })?,
        )
    } else {
        None
    };

    let old = crate::services::mcp::xaa_idp_login::get_xaa_idp_settings();
    let old_issuer = old.as_ref().map(|value| value.issuer.clone());
    let old_client_id = old.as_ref().map(|value| value.client_id.clone());

    update_user_xaa_idp(Some(crate::utils::settings::types::XaaIdpSettings {
        issuer: issuer.clone(),
        client_id: client_id.clone(),
        callback_port,
    }))
    .map_err(|error| cli_error(format!("Error writing settings: {error}")))?;

    if let Some(old_issuer) = old_issuer {
        if crate::services::mcp::xaa_idp_login::issuer_key(&old_issuer)
            != crate::services::mcp::xaa_idp_login::issuer_key(&issuer)
        {
            crate::services::mcp::xaa_idp_login::clear_idp_id_token(&old_issuer)?;
            crate::services::mcp::xaa_idp_login::clear_idp_client_secret(&old_issuer)?;
        } else if old_client_id.as_deref() != Some(client_id.as_str()) {
            crate::services::mcp::xaa_idp_login::clear_idp_id_token(&old_issuer)?;
            crate::services::mcp::xaa_idp_login::clear_idp_client_secret(&old_issuer)?;
        }
    }

    if let Some(secret) = secret {
        crate::services::mcp::xaa_idp_login::save_idp_client_secret(&issuer, &secret).map_err(|error| {
            cli_error(format!(
                "Error: settings written but keychain save failed — {error}. Re-run with --client-secret once keychain is available."
            ))
        })?;
    }
    println!("XAA IdP connection configured for {issuer}");
    Ok(())
}

fn run_xaa_login(args: &[String], rt: &tokio::runtime::Runtime) -> anyhow::Result<()> {
    let idp = crate::services::mcp::xaa_idp_login::get_xaa_idp_settings().ok_or_else(|| {
        cli_error("Error: no XAA IdP connection. Run 'claude mcp xaa setup' first.")
    })?;
    if let Some(id_token) = option_value(args, "--id-token") {
        let expires_at = crate::services::mcp::xaa_idp_login::save_idp_id_token_from_jwt(
            &idp.issuer,
            &id_token,
        )?;
        println!(
            "id_token cached for {} (expires {})",
            idp.issuer,
            format_iso_millis(expires_at)
        );
        return Ok(());
    }
    if has_flag(args, "--force") {
        crate::services::mcp::xaa_idp_login::clear_idp_id_token(&idp.issuer)?;
    }
    if crate::services::mcp::xaa_idp_login::get_cached_idp_id_token(&idp.issuer).is_some() {
        println!(
            "Already logged in to {} (cached id_token still valid). Use --force to re-login.",
            idp.issuer
        );
        return Ok(());
    }
    println!("Opening browser for IdP login at {}…", idp.issuer);
    let issuer_for_callback = idp.issuer.clone();
    let result = rt.block_on(crate::services::mcp::xaa_idp_login::acquire_idp_id_token(
        crate::services::mcp::xaa_idp_login::IdpLoginOptions {
            idp_issuer: idp.issuer.clone(),
            idp_client_id: idp.client_id,
            idp_client_secret: crate::services::mcp::xaa_idp_login::get_idp_client_secret(
                &idp.issuer,
            ),
            callback_port: idp.callback_port,
            on_authorization_url: Some(std::sync::Arc::new(move |url| {
                let _ = &issuer_for_callback;
                println!("If the browser did not open, visit:\n  {url}");
            })),
            skip_browser_open: false,
        },
    ));
    match result {
        Ok(_) => {
            println!("Logged in. MCP servers with --xaa will now authenticate silently.");
            Ok(())
        }
        Err(error) => Err(cli_error(format!("IdP login failed: {error}"))),
    }
}

fn run_xaa_show() -> anyhow::Result<()> {
    let Some(idp) = crate::services::mcp::xaa_idp_login::get_xaa_idp_settings() else {
        println!("No XAA IdP connection configured.");
        return Ok(());
    };
    let has_secret =
        crate::services::mcp::xaa_idp_login::get_idp_client_secret(&idp.issuer).is_some();
    let has_id_token =
        crate::services::mcp::xaa_idp_login::get_cached_idp_id_token(&idp.issuer).is_some();
    println!("Issuer:        {}", idp.issuer);
    println!("Client ID:     {}", idp.client_id);
    if let Some(port) = idp.callback_port {
        println!("Callback port: {port}");
    }
    println!(
        "Client secret: {}",
        if has_secret {
            "(stored in keychain)"
        } else {
            "(not set — PKCE-only)"
        }
    );
    println!(
        "Logged in:     {}",
        if has_id_token {
            "yes (id_token cached)"
        } else {
            "no — run 'claude mcp xaa login'"
        }
    );
    Ok(())
}

fn run_xaa_clear() -> anyhow::Result<()> {
    let idp = crate::services::mcp::xaa_idp_login::get_xaa_idp_settings();
    update_user_xaa_idp(None)
        .map_err(|error| cli_error(format!("Error writing settings: {error}")))?;
    if let Some(idp) = idp {
        crate::services::mcp::xaa_idp_login::clear_idp_id_token(&idp.issuer)?;
        crate::services::mcp::xaa_idp_login::clear_idp_client_secret(&idp.issuer)?;
    }
    println!("XAA IdP connection cleared");
    Ok(())
}

fn run_mcp_xaa_cli(args: &[String], rt: &tokio::runtime::Runtime) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("setup") => run_xaa_setup(&args[1..]),
        Some("login") => run_xaa_login(&args[1..], rt),
        Some("show") => run_xaa_show(),
        Some("clear") => run_xaa_clear(),
        Some(other) => Err(cli_error(format!("error: unknown command '{other}'"))),
        None => Err(cli_error(
            "error: missing XAA command (expected setup, login, show, or clear)",
        )),
    }
}

fn parts(args: &str) -> Vec<&str> {
    args.trim().split_whitespace().collect()
}

/// Returns the official `onComplete(...)` output for the current no-client MCP
/// state. This mirrors the visible strings from `MCPSettings`, `MCPToggle`, and
/// `MCPReconnect` without instantiating MCP clients or touching settings.
#[cfg(test)]
fn local_output_for_args(args: &str) -> String {
    let parts = parts(args);
    match parts.as_slice() {
        [] | ["no-redirect"] => NO_MCP_SERVERS_CONFIGURED.to_string(),
        ["reconnect", rest @ ..] if !rest.is_empty() => {
            format!("MCP server \"{}\" not found", rest.join(" "))
        }
        ["enable"] => "All MCP servers are already enabled".to_string(),
        ["disable"] => "All MCP servers are already disabled".to_string(),
        ["enable", rest @ ..] | ["disable", rest @ ..] if !rest.is_empty() => {
            let target = rest.join(" ");
            if target == "all" {
                if parts[0] == "enable" {
                    "All MCP servers are already enabled".to_string()
                } else {
                    "All MCP servers are already disabled".to_string()
                }
            } else {
                format!("MCP server \"{target}\" not found")
            }
        }
        _ => NO_MCP_SERVERS_CONFIGURED.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct McpTogglePlan {
    names: Vec<String>,
    result: String,
}

/// Maps to: CC `commands/mcp/mcp.tsx#MCPToggle` target selection and
/// `onComplete(...)` string generation.
fn mcp_toggle_plan_for_clients(
    action: &str,
    target: &str,
    clients: &[McpServerConnection],
) -> McpTogglePlan {
    let is_enabling = action == "enable";
    let clients = clients
        .iter()
        .filter(|client| client.name() != "ide")
        .collect::<Vec<_>>();
    let names = if target == "all" {
        clients
            .iter()
            .filter(|client| {
                if is_enabling {
                    client.connection_type() == McpServerConnectionType::Disabled
                } else {
                    client.connection_type() != McpServerConnectionType::Disabled
                }
            })
            .map(|client| client.name().to_owned())
            .collect::<Vec<_>>()
    } else {
        clients
            .iter()
            .filter(|client| client.name() == target)
            .map(|client| client.name().to_owned())
            .collect::<Vec<_>>()
    };

    let result = if names.is_empty() {
        if target == "all" {
            format!(
                "All MCP servers are already {}",
                if is_enabling { "enabled" } else { "disabled" }
            )
        } else {
            format!("MCP server \"{target}\" not found")
        }
    } else if target == "all" {
        format!(
            "{} {} MCP server(s)",
            if is_enabling { "Enabled" } else { "Disabled" },
            names.len()
        )
    } else {
        format!(
            "MCP server \"{target}\" {}",
            if is_enabling { "enabled" } else { "disabled" }
        )
    };

    McpTogglePlan { names, result }
}

fn dispatch_mcp_toggle_plan(
    plan: &McpTogglePlan,
    toggle_mcp_server: crate::services::mcp::mcp_connection_manager::ToggleMcpServer,
) {
    if plan.names.is_empty() {
        return;
    }

    for name in plan.names.clone() {
        // Maps to: CC `commands/mcp/mcp.tsx:21,` — dispatch through
        // `useMcpToggleEnabled()`. The manager owns config lookup (cached
        // getGlobalConfig-equivalent), pending update, persisted enable
        // mutation, and reconnect/disable lifecycle.
        let toggle_mcp_server = toggle_mcp_server.clone();
        tokio::spawn(async move {
            let _ = toggle_mcp_server.call(&name).await;
        });
    }
}

#[derive(Default, Props)]
pub struct McpCommandPanelProps<'a> {
    pub args: String,
    pub on_close: HandlerMut<'a, ()>,
    pub on_result: HandlerMut<'a, String>,
}

#[component]
pub fn McpCommandPanel<'a>(
    props: &mut McpCommandPanelProps<'a>,
    mut hooks: Hooks,
) -> impl Into<AnyElement<'static>> {
    // Maps to: CC `commands/mcp/mcp.tsx:20-21` — `useAppState(s => s.mcp.clients)`
    // for the read and `useMcpToggleEnabled()` for the write. There is no
    // `useMcp` at the source.
    let mcp_clients =
        crate::state::app_state::use_app_state(&mut hooks, |state| state.mcp.clients.clone());
    let toggle_mcp_server =
        crate::services::mcp::mcp_connection_manager::use_mcp_toggle_enabled(&mut hooks);
    let mut pending_result = hooks.use_state(|| Option::<String>::None);
    let mut did_run_effect = hooks.use_state(|| false);

    let pending_result_value = { pending_result.read().clone() };
    if let Some(result) = pending_result_value {
        pending_result.set(None);
        (props.on_result)(result);
    }

    let args = props.args.trim().to_string();
    let arg_parts = parts(&args);

    if arg_parts.is_empty() || arg_parts == ["no-redirect"] {
        let complete_state = pending_result;
        return element! {
            MCPSettings(on_complete: move |result: String| {
                let mut complete_state = complete_state;
                complete_state.set(Some(result));
            })
        }
        .into_any();
    }

    if let ["reconnect", rest @ ..] = arg_parts.as_slice() {
        if !rest.is_empty() {
            let complete_state = pending_result;
            return element! {
                MCPReconnect(
                    server_name: rest.join(" "),
                    on_complete: move |result: String| {
                        let mut complete_state = complete_state;
                        complete_state.set(Some(result));
                    },
                )
            }
            .into_any();
        }
    }

    if matches!(arg_parts.first().copied(), Some("enable" | "disable")) {
        let action = arg_parts[0];
        let target = if arg_parts.len() > 1 {
            arg_parts[1..].join(" ")
        } else {
            "all".to_string()
        };
        let plan = mcp_toggle_plan_for_clients(action, &target, &mcp_clients);
        if !did_run_effect.get() {
            did_run_effect.set(true);
            dispatch_mcp_toggle_plan(&plan, toggle_mcp_server);
            (props.on_result)(plan.result.clone());
        }
        return element! { View {} }.into_any();
    }

    let complete_state = pending_result;
    element! {
        MCPSettings(on_complete: move |result: String| {
            let mut complete_state = complete_state;
            complete_state.set(Some(result));
        })
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::test_env::{EnvVarGuard, TEST_ENV_LOCK};
    use crate::utils::theme;
    use futures::{StreamExt, stream};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn with_temp_config_home(test: impl FnOnce(&std::path::Path)) {
        let _env_lock = TEST_ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "cometix-mcp-xaa-command-test-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _config_guard = EnvVarGuard::set("CLAUDE_CONFIG_DIR", &dir);
        test(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_get_issue_redaction_removes_normalized_url_credentials_and_auth_values() {
        let url_password = "url-password";
        let mut config =
            crate::services::mcp::types::ScopedMcpServerConfig::stdio_for_test("redact");
        config.url = Some(format!(
            "http://url-user:{url_password}@example.invalid/private-path?access_token=url-secret"
        ));
        config
            .headers
            .insert("Authorization".into(), "Bearer static-secret".into());
        config.env.insert("TOKEN".into(), "env-secret".into());
        config.auth_token = Some("auth-secret".into());
        let error = format!(
            "dial http://url-user:{url_password}@example.invalid/private-path?access_token=url-secret Authorization: Bearer dynamic-secret TOKEN=env-secret auth-secret"
        );

        let redacted = redact_mcp_issue(&error, &config);
        for secret in [
            "url-user",
            url_password,
            "private-path",
            "url-secret",
            "static-secret",
            "dynamic-secret",
            "env-secret",
            "auth-secret",
        ] {
            assert!(!redacted.contains(secret), "{secret} leaked in {redacted}");
        }
        assert!(redacted.contains("<redacted URL>"), "{redacted}");
        assert!(redacted.contains("Authorization=REDACTED"), "{redacted}");
    }

    #[test]
    fn mcp_get_issue_redaction_covers_url_normalization() {
        let url_password = "url-password";
        let mut config =
            crate::services::mcp::types::ScopedMcpServerConfig::stdio_for_test("redact");
        config.url = Some(format!(
            "http://User:{url_password}@EXAMPLE.invalid/private-path?access_token=url-secret"
        ));
        let error = format!(
            "dial http://user:{url_password}@example.invalid/private-path?access_token=url-secret"
        );

        let redacted = redact_mcp_issue(&error, &config);
        assert!(!redacted.contains(url_password), "{redacted}");
        assert!(!redacted.contains("url-secret"), "{redacted}");
        assert!(!redacted.contains("private-path"), "{redacted}");
        assert!(redacted.contains("access_token=REDACTED"), "{redacted}");
    }

    fn canvas_text(canvas: &Canvas) -> String {
        canvas.to_string()
    }

    fn app_state_with_mcp_clients(
        clients: Vec<McpServerConnection>,
    ) -> crate::state::app_state_store::AppState {
        crate::state::app_state_store::AppState {
            mcp: Arc::new(crate::state::app_state_store::McpState {
                clients,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn xaa_setup_validation_matches_official_https_and_loopback_rules() {
        assert!(validate_setup_issuer("https://idp.example.com/tenant").is_ok());
        assert!(validate_setup_issuer("http://localhost:8080/issuer").is_ok());
        assert!(validate_setup_issuer("http://127.0.0.1:8080/issuer").is_ok());
        assert!(validate_setup_issuer("http://[::1]:8080/issuer").is_ok());
        let error = validate_setup_issuer("http://idp.example.com/issuer")
            .expect_err("remote plaintext issuer must be rejected");
        assert!(
            error.to_string().contains("must use https://"),
            "error={error}"
        );
    }

    #[test]
    fn xaa_setup_writes_user_settings_and_removes_stale_callback_port() {
        with_temp_config_home(|home| {
            std::fs::write(
                home.join("settings.json"),
                r#"{"model":"sonnet","xaaIdp":{"issuer":"https://old.example.com/","clientId":"old","callbackPort":3118}}"#,
            )
            .unwrap();

            run_xaa_setup(&[
                "--issuer".to_string(),
                "https://IDP.example.com/tenant/".to_string(),
                "--client-id".to_string(),
                "cc-id".to_string(),
            ])
            .unwrap();

            let value: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
                    .unwrap();
            assert_eq!(
                value.get("model").and_then(serde_json::Value::as_str),
                Some("sonnet")
            );
            let xaa = value.get("xaaIdp").expect("xaaIdp written");
            assert_eq!(
                xaa.get("issuer").and_then(serde_json::Value::as_str),
                Some("https://IDP.example.com/tenant/")
            );
            assert_eq!(
                xaa.get("clientId").and_then(serde_json::Value::as_str),
                Some("cc-id")
            );
            assert!(
                xaa.get("callbackPort").is_none(),
                "callbackPort must not leak from old setup: {xaa}"
            );
        });
    }

    #[test]
    fn mcp_outputs_match_official_no_client_on_complete_paths() {
        assert_eq!(local_output_for_args(""), NO_MCP_SERVERS_CONFIGURED);
        assert_eq!(
            local_output_for_args("no-redirect"),
            NO_MCP_SERVERS_CONFIGURED
        );
        assert_eq!(
            local_output_for_args("enable"),
            "All MCP servers are already enabled"
        );
        assert_eq!(
            local_output_for_args("disable"),
            "All MCP servers are already disabled"
        );
        assert_eq!(
            local_output_for_args("enable docs server"),
            "MCP server \"docs server\" not found"
        );
        assert_eq!(
            local_output_for_args("reconnect docs"),
            "MCP server \"docs\" not found"
        );
    }

    #[test]
    fn mcp_toggle_plan_matches_official_mcp_toggle_selection_and_copy() {
        use crate::services::mcp::types::{ScopedMcpServerConfig, Transport};

        let ide_config = ScopedMcpServerConfig {
            transport: Transport::SseIde,
            command: None,
            url: Some("http://127.0.0.1:1234/sse".to_string()),
            ide_name: Some("IDE".to_string()),
            ..ScopedMcpServerConfig::stdio_for_test("unused")
        };
        let clients = vec![
            McpServerConnection::connected_for_test(
                "enabled",
                ScopedMcpServerConfig::stdio_for_test("enabled-mcp"),
            ),
            McpServerConnection::disabled(
                "disabled",
                ScopedMcpServerConfig::stdio_for_test("disabled-mcp"),
            ),
            McpServerConnection::connected_for_test("ide", ide_config),
        ];

        assert_eq!(
            mcp_toggle_plan_for_clients("enable", "all", &clients),
            McpTogglePlan {
                names: vec!["disabled".to_string()],
                result: "Enabled 1 MCP server(s)".to_string(),
            }
        );
        assert_eq!(
            mcp_toggle_plan_for_clients("disable", "all", &clients),
            McpTogglePlan {
                names: vec!["enabled".to_string()],
                result: "Disabled 1 MCP server(s)".to_string(),
            }
        );
        assert_eq!(
            mcp_toggle_plan_for_clients("enable", "enabled", &clients),
            McpTogglePlan {
                names: vec!["enabled".to_string()],
                result: "MCP server \"enabled\" enabled".to_string(),
            }
        );
        assert_eq!(
            mcp_toggle_plan_for_clients("disable", "missing", &clients).result,
            "MCP server \"missing\" not found"
        );
    }

    /// Renders `/mcp <args>` over the default AppState, which has no MCP
    /// clients, and returns what it completed with and the last canvas.
    fn render_panel_without_clients(args: &str) -> (Vec<String>, String) {
        let results = Arc::new(Mutex::new(Vec::<String>::new()));
        let results_for_handler = Arc::clone(&results);
        let last = Arc::new(Mutex::new(String::new()));
        let last_for_loop = Arc::clone(&last);
        let args = args.to_string();

        futures::executor::block_on(async move {
            let current_theme = *theme::current();
            let mut app = element! {
                ContextProvider(value: Context::owned(current_theme)) {
                    crate::state::app_state::AppStateProvider(
                        children: crate::state::app_state::ProviderChildren::new(move || {
                            let results_for_handler = Arc::clone(&results_for_handler);
                            element! {
                                crate::services::mcp::mcp_connection_manager::McpConnectionManager() {
                                    McpCommandPanel(
                                        args: args.clone(),
                                        on_result: move |result: String| results_for_handler.lock().expect("results mutex").push(result),
                                    )
                                }
                            }.into_any()
                        }),
                    )
                }
            };
            let mut render_loop = Box::pin(
                app.mock_terminal_render_loop(MockTerminalConfig::default().with_size(120, 24)),
            );
            for _ in 0..6 {
                let next = crate::utils::race(render_loop.next(), async {
                    futures_timer::Delay::new(Duration::from_millis(100)).await;
                    None
                })
                .await;
                let Some(canvas) = next else {
                    break;
                };
                *last_for_loop.lock().expect("last canvas mutex") = canvas.to_string();
            }
        });

        let results = results.lock().expect("results mutex").clone();
        let last = last.lock().expect("last canvas mutex").clone();
        (results, last)
    }

    #[test]
    fn mcp_panel_no_servers_completes_with_official_message_without_ui_only_panel() {
        // A server configured but not in `mcp.clients` is not listed: the
        // settings view reads AppState only, as CC's does.
        let _env_guard = TEST_ENV_LOCK.lock().unwrap();
        let mut global_config = crate::utils::config::GlobalConfig::default();
        global_config.mcp_servers = Some(serde_json::json!({"docs":{"command":"docs-mcp"}}));
        crate::utils::config::set_test_global_config(Some(global_config));

        let (results, last) = render_panel_without_clients("");
        crate::utils::config::set_test_global_config(None);

        assert_eq!(results, [NO_MCP_SERVERS_CONFIGURED.to_string()]);
        assert!(!last.contains("UI-only build"), "canvas=\n{last}");
        assert!(!last.contains("Manage MCP servers"), "canvas=\n{last}");
    }

    /// CC `commands/mcp/mcp.tsx:20`: `/mcp enable|disable` reads
    /// `s.mcp.clients` and nothing else.
    #[test]
    fn mcp_toggle_without_clients_reports_the_server_not_found() {
        let (results, _) = render_panel_without_clients("disable docs");
        assert_eq!(results, ["MCP server \"docs\" not found".to_string()]);
    }

    #[test]
    fn mcp_panel_unknown_args_falls_back_to_live_settings_state_like_official_call() {
        let _env_guard = TEST_ENV_LOCK.lock().unwrap();
        let temp_dir =
            std::env::temp_dir().join(format!("cometix-mcp-panel-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        // MCPSettings reads agent definitions from the cwd; a scratch cwd keeps
        // the repository's own `.claude/agents` out of the server list.
        struct CwdGuard(std::path::PathBuf);
        impl Drop for CwdGuard {
            fn drop(&mut self) {
                let _ = std::env::set_current_dir(&self.0);
            }
        }

        let _cwd = CwdGuard(std::env::current_dir().unwrap());
        std::env::set_current_dir(&temp_dir).unwrap();

        let current_theme = *theme::current();
        let initial_state = app_state_with_mcp_clients(vec![McpServerConnection::pending(
            "docs",
            crate::services::mcp::types::ScopedMcpServerConfig::stdio_for_test("docs-mcp"),
        )]);

        let canvas = element! {
            ContextProvider(value: Context::owned(current_theme)) {
                // AppStateProvider is OUTSIDE the manager, matching
                // production nesting (Provider -> REPL -> manager). The
                // configured server is already a `pending` record in
                // `mcp.clients`, as `initializeServersAsPending` leaves it
                // before the settings view can render.
                crate::state::app_state::AppStateProvider(
                    initial_state: Some(initial_state),
                    children: crate::state::app_state::ProviderChildren::new(|| element! {
                        crate::services::mcp::mcp_connection_manager::McpConnectionManager() {
                            McpCommandPanel(args: "unexpected".to_string())
                        }
                    }.into_any()),
                )
            }
        }
        .render(Some(120));
        let text = canvas_text(&canvas);

        assert!(text.contains("Manage MCP servers"), "canvas=\n{text}");
        assert!(text.contains("1 server"), "canvas=\n{text}");
        assert!(text.contains("docs"), "canvas=\n{text}");
        assert!(!text.contains("0 servers"), "canvas=\n{text}");
        assert_eq!(
            text.matches("↑↓ to navigate").count(),
            1,
            "the command wrapper must not duplicate MCPListPanel's footer: canvas=\n{text}"
        );

        let _ = std::fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn mcp_panel_esc_completes_through_mcp_settings_without_outer_footer_or_cancel_owner() {
        let current_theme = *theme::current();
        let close_count = Arc::new(Mutex::new(0usize));
        let close_for_handler = Arc::clone(&close_count);
        let results = Arc::new(Mutex::new(Vec::<String>::new()));
        let results_for_handler = Arc::clone(&results);
        let initial_state = app_state_with_mcp_clients(vec![McpServerConnection::pending(
            "docs",
            crate::services::mcp::types::ScopedMcpServerConfig::stdio_for_test("docs-mcp"),
        )]);

        futures::executor::block_on(async move {
            let mut app = element! {
                ContextProvider(value: Context::owned(
                    crate::keybindings::keybinding_context::KeybindingRuntime::with_default_bindings()
                )) {
                    ContextProvider(value: Context::owned(current_theme)) {
                        // The pending client this test drives Esc against is
                        // a `mcp.clients` record, which is all the settings
                        // view reads (CC `MCPSettings.tsx:32-34`).
                        crate::state::app_state::AppStateProvider(
                            initial_state: Some(initial_state),
                            children: crate::state::app_state::ProviderChildren::new(move || {
                                let close_for_handler = Arc::clone(&close_for_handler);
                                let results_for_handler = Arc::clone(&results_for_handler);
                                element! {
                                    crate::services::mcp::mcp_connection_manager::McpConnectionManager() {
                                        McpCommandPanel(
                                        args: String::new(),
                                        on_close: move |_| {
                                            *close_for_handler.lock().expect("close mutex") += 1;
                                        },
                                        on_result: move |result| {
                                            results_for_handler.lock().expect("result mutex").push(result);
                                        },
                                        )
                                    }
                                }.into_any()
                            }),
                        )
                    }
                }
            };
            let mut render_loop = Box::pin(
                app.mock_terminal_render_loop(
                    MockTerminalConfig::with_events(stream::iter(vec![TerminalEvent::Key(
                        KeyEvent::new(KeyEventKind::Press, KeyCode::Esc),
                    )]))
                    .with_size(100, 24),
                ),
            );
            for _ in 0..8 {
                let next = crate::utils::race(render_loop.next(), async {
                    futures_timer::Delay::new(Duration::from_millis(100)).await;
                    None
                })
                .await;
                if next.is_none() {
                    break;
                }
            }
        });

        assert_eq!(*close_count.lock().expect("close mutex"), 0);
        assert_eq!(
            results.lock().expect("result mutex").as_slice(),
            &["MCP dialog dismissed".to_string()]
        );
    }

    #[test]
    fn desktop_import_scope_accepts_official_values_and_defaults_to_local() {
        let scope = |args: &[&str]| {
            parse_desktop_import_scope(
                &args.iter().map(|value| value.to_string()).collect::<Vec<_>>(),
            )
            .unwrap()
        };
        assert_eq!(scope(&[]), crate::services::mcp::types::ConfigScope::Local);
        assert_eq!(
            scope(&["-s", "user"]),
            crate::services::mcp::types::ConfigScope::User
        );
        assert_eq!(
            scope(&["--scope", "project"]),
            crate::services::mcp::types::ConfigScope::Project
        );
        assert_eq!(
            scope(&["--scope=local"]),
            crate::services::mcp::types::ConfigScope::Local
        );
    }

    #[test]
    fn desktop_import_scope_rejects_invalid_and_missing_values() {
        let error = parse_desktop_import_scope_value("enterprise")
            .expect_err("enterprise is not an import target");
        assert!(error.to_string().contains("is not one of"), "{error}");
        let args = vec!["-s".to_string()];
        assert!(parse_desktop_import_scope(&args).is_err());
        let args = vec!["--bogus".to_string()];
        assert!(parse_desktop_import_scope(&args).is_err());
    }

    #[test]
    fn wsl_desktop_config_path_follows_official_userprofile_mapping() {
        assert_eq!(
            wsl_desktop_config_path(r"C:\Users\alice"),
            Some(std::path::PathBuf::from(
                "/mnt/c/Users/alice/AppData/Roaming/Claude/claude_desktop_config.json"
            ))
        );
        assert_eq!(
            wsl_desktop_config_path("D:/tester"),
            Some(std::path::PathBuf::from(
                "/mnt/d/tester/AppData/Roaming/Claude/claude_desktop_config.json"
            ))
        );
        assert_eq!(wsl_desktop_config_path("relative/path"), None);
    }

    #[test]
    fn desktop_mcp_servers_reads_and_sorts_the_servers_object() {
        let config = serde_json::json!({
            "mcpServers": {
                "zeta": { "command": "z" },
                "alpha": { "command": "a" }
            }
        });
        let servers = desktop_mcp_servers(&config).unwrap();
        assert_eq!(
            servers.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "zeta"]
        );
        assert_eq!(servers[0].1["command"], "a");

        let error = desktop_mcp_servers(&serde_json::json!({}))
            .expect_err("a config without mcpServers is rejected");
        assert!(error.to_string().contains("mcpServers"), "{error}");
    }

    #[test]
    fn desktop_import_assigns_numbered_suffixes_to_colliding_names() {
        with_temp_config_home(|_home| {
            let _writes = EnvVarGuard::set("COMETIX_WRITE_ENABLED", "1");
            // Seed a colliding server through the same config service used by
            // `mcp add`, so the import observes a real existing configuration.
            crate::services::mcp::config::add_mcp_server_config(
                "docs",
                &serde_json::json!({ "command": "old-docs" }),
                crate::services::mcp::types::ConfigScope::User,
            )
            .unwrap();

            let servers = vec![
                ("docs".to_string(), serde_json::json!({ "command": "new-docs" })),
                ("fresh".to_string(), serde_json::json!({ "command": "fresh-cmd" })),
            ];
            let final_names = import_desktop_mcp_servers(
                &servers,
                &["docs".to_string()],
                crate::services::mcp::types::ConfigScope::User,
            )
            .unwrap();
            assert_eq!(final_names, vec!["docs_1", "fresh"]);

            let configs = crate::services::mcp::config::get_mcp_configs_by_scope_readonly(
                crate::services::mcp::types::ConfigScope::User,
                &crate::utils::config::load_global_config(),
                &crate::utils::config::get_current_project_config(),
            );
            assert!(configs.servers.contains_key("docs"));
            assert!(configs.servers.contains_key("docs_1"));
            assert!(configs.servers.contains_key("fresh"));
            assert_eq!(
                configs.servers["docs_1"].command.as_deref(),
                Some("new-docs")
            );
        });
    }
}
