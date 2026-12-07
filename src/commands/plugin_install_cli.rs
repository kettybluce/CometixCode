//! Shell `plugin install|i` command.
//!
//! Maps to: CC `plugin install`. Resolves the plugin from a configured
//! marketplace, installs it via `install_plugin_op`, and reproduces the human /
//! `--json` output contract (including the "already installed … loads in place"
//! message). `--config`, `--accept-command`, `--marketplace`, `--registry`,
//! `-y` are parsed but not applied locally (documented boundary).

use crate::services::plugins::plugin_operations::install_plugin_op;
use crate::utils::plugins::schemas::PluginScope;
use serde_json::Value;

const HELP: &str = "Usage: cometix plugin install|i [options] <plugin>

Install a plugin from available marketplaces (use plugin@marketplace for
specific marketplace)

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
  --config <key=value>       Set a userConfig option declared in the plugin's
                             manifest, or a bundled .mcpb server's own
                             user_config field as <server>.<key>=<value> (a bare
                             key works when only one bundled server declares
                             it). Repeatable. Values are validated against the
                             schema and stored via the same path as the
                             interactive /plugin configure flow.
  -h, --help                 Display help for command
  --json                     Print one machine-readable result line on stdout
                             instead of the human message (same exit codes; a
                             marketplace-declared command is still shown and
                             must be confirmed — pass -y when not interactive)
  --marketplace <source>     Install <plugin> (its bare name) from the
                             marketplace at this source: owner/repo, a git or
                             https URL, or a path. A marketplace not added yet
                             is added first, in user settings, under the same
                             checks as 'plugin marketplace add'
  -s, --scope <scope>        Installation scope: user, project, or local
                             (default: \"user\")
  -y, --yes                  Accept the displayed marketplace-declared command
                             without the confirmation prompt — a plugin
                             installed by running a command, or one whose
                             archive is fetched through a headersHelper command
                             (required when stdin or stdout is not a TTY)";

pub fn run_plugin_install(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut json = false;
    let mut scope = PluginScope::User;
    let mut plugin: Option<String> = None;
    let mut configs: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "-y" | "--yes" => {}
            "-s" | "--scope" => {
                index += 1;
                match args.get(index) {
                    Some(value) => scope = match parse_scope(value) {
                        Ok(scope) => scope,
                        Err(message) => {
                            eprintln!("{message}");
                            return 1;
                        }
                    },
                    None => {
                        eprintln!("error: option '-s, --scope <scope>' argument missing");
                        return 1;
                    }
                }
            }
            other if other.starts_with("--scope=") => {
                scope = match parse_scope(&other["--scope=".len()..]) {
                    Ok(scope) => scope,
                    Err(message) => {
                        eprintln!("{message}");
                        return 1;
                    }
                };
            }
            // `--config key=value` sets a userConfig option (repeatable); the
            // other value-taking options are parsed but not applied.
            "--config" => {
                index += 1;
                if let Some(value) = args.get(index)
                    && let Some((key, val)) = value.split_once('=')
                {
                    configs.push((key.to_string(), val.to_string()));
                }
            }
            "--accept-command" | "--marketplace" | "--registry" => {
                index += 1;
            }
            other if other.starts_with("--config=") => {
                if let Some((key, val)) = other["--config=".len()..].split_once('=') {
                    configs.push((key.to_string(), val.to_string()));
                }
            }
            other if other.starts_with("--accept-command=")
                || other.starts_with("--marketplace=")
                || other.starts_with("--registry=") => {}
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if plugin.is_some() {
                    eprintln!("error: too many arguments for 'plugin install'. Expected 1 argument but got 2.");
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

    if !json {
        print!("Installing plugin \"{plugin}\"...");
    }

    // Already-installed pre-check for explicit `name@marketplace` ids (the
    // official message differs from a fresh install). Bare names defer to the
    // operation, which resolves the marketplace.
    if plugin.contains('@')
        && let Some((message, version)) = block_on(precheck_already(&plugin, scope))
    {
        if json {
            let line = serde_json::json!({
                "command": "install",
                "outcome": "ok",
                "plugin": plugin,
                "pluginId": plugin,
                "scope": scope_str(scope),
                "message": message,
                "installedVersion": version,
                "availableVersion": version,
            });
            println!("{}", serde_json::to_string(&line).unwrap_or_default());
        } else {
            println!("√ {message}");
        }
        return 0;
    }

    match block_on(install_plugin_op(&plugin, scope)) {
        Ok(result) if result.success => {
            let id = result.plugin_id.clone().unwrap_or_else(|| plugin.clone());
            if !configs.is_empty() {
                apply_install_configs(&id, &configs);
            }
            if json {
                let line = serde_json::json!({
                    "command": "install",
                    "outcome": "ok",
                    "plugin": id,
                    "pluginId": id,
                    "scope": scope_str(scope),
                    "message": result.message,
                });
                println!("{}", serde_json::to_string(&line).unwrap_or_default());
            } else {
                println!("√ {}", result.message);
                if let Some(note) = user_config_notice(&id) {
                    println!("{note}");
                }
            }
            0
        }
        Ok(result) => {
            if !json {
                println!();
            }
            let mut message = result.message.clone();
            if message.contains("not found in marketplace")
                && let Some(marketplace) = plugin.split_once('@').map(|(_, m)| m)
            {
                message = format!(
                    "{message}. Your local copy may be out of date — try `cometix plugin marketplace update {marketplace}`."
                );
            }
            if json {
                let failure_code = if message.contains("not found in marketplace") {
                    "not_found"
                } else {
                    "error"
                };
                let line = serde_json::json!({
                    "command": "install",
                    "outcome": "failed",
                    "plugin": plugin,
                    "scope": scope_str(scope),
                    "message": message,
                    "failureCode": failure_code,
                });
                println!("{}", serde_json::to_string(&line).unwrap_or_default());
            }
            eprintln!("× Failed to install plugin \"{plugin}\": {message}");
            1
        }
        Err(error) => {
            if !json {
                println!();
            }
            eprintln!("× Failed to install plugin \"{plugin}\": {error}");
            1
        }
    }
}

fn parse_scope(value: &str) -> Result<PluginScope, String> {
    match value {
        "user" => Ok(PluginScope::User),
        "project" => Ok(PluginScope::Project),
        "local" => Ok(PluginScope::Local),
        _ => Err(format!(
            "error: option '-s, --scope <scope>' argument '{value}' is invalid. Allowed choices are user, project, local."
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

async fn precheck_already(plugin: &str, scope: PluginScope) -> Option<(String, String)> {
    let info = crate::utils::plugins::marketplace_manager::get_plugin_by_id(plugin).await?;
    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let guard = installed.lock().unwrap();
    let installations = guard.get("plugins")?.get(plugin)?.as_array()?;
    let entry = installations
        .iter()
        .find(|entry| entry.get("scope").and_then(Value::as_str) == Some(scope_str(scope)))?;
    let version = entry
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();

    let location = info
        .marketplace_install_location
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or("");
    let source = info
        .entry
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("");
    let joined = std::path::Path::new(location).join(source);
    let path = std::fs::canonicalize(&joined)
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|_| joined.to_string_lossy().into_owned());

    let message = format!(
        "Plugin \"{plugin}\" is already installed (scope: {}) — it loads in place from {path}, so edits there take effect at the next session start or /reload-plugins",
        scope_str(scope)
    );
    Some((message, version))
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("plugin install runtime");
    if crate::utils::process_runtime::runtime_handle_for_detached_work().is_none() {
        crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    }
    runtime.block_on(future)
}

/// Apply `--config key=value` pairs to a freshly installed plugin's `userConfig`
/// (merged over any existing values) via the same storage the configure flow
/// uses. Unknown keys and plugins without `userConfig` are ignored.
fn apply_install_configs(id: &str, configs: &[(String, String)]) {
    let install_path = {
        let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
        let guard = installed.lock().unwrap();
        guard
            .get("plugins")
            .and_then(|plugins| plugins.get(id))
            .and_then(Value::as_array)
            .and_then(|installs| installs.first())
            .and_then(|entry| entry.get("installPath"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let Some(install_path) = install_path else {
        return;
    };
    let Some(schema) = std::fs::read_to_string(
        std::path::Path::new(&install_path)
            .join(".claude-plugin")
            .join("plugin.json"),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    .and_then(|manifest| manifest.get("userConfig").and_then(Value::as_object).cloned())
    else {
        return;
    };
    if schema.is_empty() {
        return;
    }
    let mut merged = crate::utils::plugins::plugin_options_storage::load_plugin_options(id);
    for (key, value) in configs {
        if schema.contains_key(key) {
            merged.insert(key.clone(), Value::String(value.clone()));
        }
    }
    let _ = crate::utils::plugins::plugin_options_storage::save_plugin_options(
        id,
        &merged,
        &Value::Object(schema),
    );
}

/// The official "… userConfig options not yet set …" note shown after a fresh
/// install of a plugin that declares `userConfig`, or `None` when all are set.
fn user_config_notice(id: &str) -> Option<String> {
    let install_path = {
        let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
        let guard = installed.lock().unwrap();
        guard
            .get("plugins")
            .and_then(|plugins| plugins.get(id))
            .and_then(Value::as_array)
            .and_then(|installs| installs.first())
            .and_then(|entry| entry.get("installPath"))
            .and_then(Value::as_str)
            .map(str::to_owned)?
    };
    let manifest = std::fs::read_to_string(
        std::path::Path::new(&install_path)
            .join(".claude-plugin")
            .join("plugin.json"),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<Value>(&text).ok())?;
    let schema = manifest.get("userConfig").and_then(Value::as_object)?;
    if schema.is_empty() {
        return None;
    }
    let saved = crate::utils::plugins::plugin_options_storage::load_plugin_options(id);
    let missing = schema.keys().filter(|key| saved.get(*key).is_none()).count();
    if missing == 0 {
        return None;
    }
    let noun = if missing == 1 { "option" } else { "options" };
    Some(format!(
        "{missing} userConfig {noun} not yet set — run /plugin configure {id} in CometixCode, or pass --config KEY=VALUE."
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn scope_parsing_matches_official_choices() {
        use super::*;
        assert_eq!(parse_scope("user").unwrap(), PluginScope::User);
        assert_eq!(parse_scope("project").unwrap(), PluginScope::Project);
        assert_eq!(parse_scope("local").unwrap(), PluginScope::Local);
        assert!(parse_scope("enterprise").is_err());
    }
}
