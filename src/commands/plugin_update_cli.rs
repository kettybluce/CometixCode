//! Shell `plugin update` command.
//!
//! Maps to: CC `plugin update`. Reuses `update_plugin_op`. For a plugin loaded
//! from a local folder it prints the "read from its folder … nothing to update"
//! note plus the "already at the latest version" result; `--json` reports
//! `updateOutcome/oldVersion/newVersion`. Genuine version-bump updates are
//! delegated to the operation (not exercised locally).

use crate::services::plugins::plugin_operations::update_plugin_op;
use crate::utils::plugins::schemas::PluginScope;
use serde_json::Value;

const HELP: &str = "Usage: cometix plugin update [options] <plugin>

Update a plugin to the latest version (restart required to apply)

Options:
  --accept-command <sha256>  Accept the marketplace-declared command (a
                             command-source install, or the headersHelper that
                             fetches the archive) whose sha256 a previous --json
                             run reported as shownCommand.sha256; counts as -y
                             for exactly that command, for that plugin and
                             marketplace catalog, and nothing else. If either
                             changed (a refresh that moved the catalog counts),
                             the run refuses and reports the command again, to
                             be shown to a person again
  -h, --help                 Display help for command
  --json                     Print one machine-readable result line on stdout
                             instead of the human message (same exit codes; a
                             marketplace-declared command is still shown and
                             must be confirmed — pass -y when not interactive)
  -s, --scope <scope>        Installation scope: user, project, local, managed
                             (default: auto-detect)
  -y, --yes                  Accept the displayed marketplace-declared command
                             without the confirmation prompt — a changed install
                             command, or the headersHelper command that fetches
                             its archive (required when stdin or stdout is not a
                             TTY)";

pub fn run_plugin_update(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut json = false;
    let mut scope_arg: Option<String> = None;
    let mut plugin: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "-y" | "--yes" => {}
            "--accept-command" => {
                index += 1;
            }
            other if other.starts_with("--accept-command=") => {}
            "-s" | "--scope" => {
                index += 1;
                match args.get(index) {
                    Some(value) => scope_arg = Some(value.clone()),
                    None => {
                        eprintln!("error: option '-s, --scope <scope>' argument missing");
                        return 1;
                    }
                }
            }
            other if other.starts_with("--scope=") => {
                scope_arg = Some(other["--scope=".len()..].to_string());
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if plugin.is_some() {
                    eprintln!("error: too many arguments for 'plugin update'. Expected 1 argument but got 2.");
                    return 1;
                }
                plugin = Some(arg.clone());
            }
        }
        index += 1;
    }
    let Some(plugin) = plugin else {
        eprintln!("error: missing required argument 'plugin'");
        return 1;
    };

    let scope = match &scope_arg {
        Some(value) => match parse_scope(value) {
            Ok(scope) => scope,
            Err(message) => {
                eprintln!("{message}");
                return 1;
            }
        },
        None => detect_scope(&plugin),
    };

    if !json {
        println!("Checking for updates for plugin \"{plugin}\"…");
    }

    let result = match block_on(update_plugin_op(&plugin, scope)) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("× Failed to update plugin \"{plugin}\": {error}");
            return 1;
        }
    };

    if !result.success {
        if json {
            let failure_code = if result.message.contains("not found") {
                "not_found"
            } else {
                "error"
            };
            let id = result.plugin_id.clone().unwrap_or_else(|| plugin.clone());
            let line = serde_json::json!({
                "command": "update",
                "outcome": "failed",
                "plugin": id,
                "pluginId": id,
                "message": result.message,
                "failureCode": failure_code,
            });
            println!("{}", serde_json::to_string(&line).unwrap_or_default());
        }
        eprintln!("× Failed to update plugin \"{plugin}\": {}", result.message);
        return 1;
    }

    let id = result.plugin_id.clone().unwrap_or_else(|| plugin.clone());
    let up_to_date = result.already_up_to_date.unwrap_or(false);
    if json {
        let line = serde_json::json!({
            "command": "update",
            "outcome": "ok",
            "plugin": id,
            "pluginId": id,
            "scope": scope_str(scope),
            "message": result.message,
            "updateOutcome": if up_to_date { "up_to_date" } else { "updated" },
            "oldVersion": result.old_version.clone().unwrap_or_default(),
            "newVersion": result.new_version.clone().unwrap_or_default(),
        });
        println!("{}", serde_json::to_string(&line).unwrap_or_default());
        return 0;
    }

    if up_to_date {
        // Local-folder plugins are read in place; note that before the result.
        if let Some((name, path)) = block_on(local_folder_note(&plugin)) {
            println!(
                "{name} is read from its folder, {path}: nothing to update. Edits there take effect at the next session start or /reload-plugins."
            );
        }
    }
    println!("√ {}", result.message);
    0
}

fn parse_scope(value: &str) -> Result<PluginScope, String> {
    match value {
        "user" => Ok(PluginScope::User),
        "project" => Ok(PluginScope::Project),
        "local" => Ok(PluginScope::Local),
        "managed" => Ok(PluginScope::Managed),
        _ => Err(format!(
            "error: option '-s, --scope <scope>' argument '{value}' is invalid. Allowed choices are user, project, local, managed."
        )),
    }
}

fn scope_str(scope: PluginScope) -> &'static str {
    match scope {
        PluginScope::User => "user",
        PluginScope::Project => "project",
        PluginScope::Local => "local",
        PluginScope::Managed => "managed",
    }
}

fn detect_scope(plugin: &str) -> PluginScope {
    let id = plugin.to_string();
    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let guard = installed.lock().unwrap();
    let scope = guard
        .get("plugins")
        .and_then(|p| p.get(&id))
        .and_then(Value::as_array)
        .and_then(|installs| installs.first())
        .and_then(|entry| entry.get("scope"))
        .and_then(Value::as_str)
        .and_then(|s| parse_scope(s).ok());
    scope.unwrap_or(PluginScope::User)
}

/// If the plugin's source is a local directory, return `(name, resolved path)`.
async fn local_folder_note(plugin: &str) -> Option<(String, String)> {
    let parsed_name = plugin.split('@').next().unwrap_or(plugin).to_string();
    let info = crate::utils::plugins::marketplace_manager::get_plugin_by_id(plugin).await?;
    let source = info.entry.get("source").and_then(Value::as_str)?;
    let location = info
        .marketplace_install_location
        .as_ref()
        .and_then(Value::as_str)?;
    let joined = std::path::Path::new(location).join(source);
    let path = std::fs::canonicalize(&joined)
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|_| joined.to_string_lossy().into_owned());
    Some((parsed_name, path))
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("plugin update runtime");
    if crate::utils::process_runtime::runtime_handle_for_detached_work().is_none() {
        crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    }
    runtime.block_on(future)
}

#[cfg(test)]
mod tests {
    #[test]
    fn scope_parsing_allows_managed() {
        use super::*;
        assert_eq!(parse_scope("managed").unwrap(), PluginScope::Managed);
        assert!(parse_scope("bogus").is_err());
    }
}
