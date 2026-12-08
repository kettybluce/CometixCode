//! Shell `plugin list` command.
//!
//! Maps to: CC `plugin list [--json]`. This is the first slice of the plugin
//! management shell surface: it reports the plugins recorded in
//! `plugins/installed_plugins.json` (text and `--json`). `--available` and
//! `--data-size` are accepted but only affect `--json` output upstream, so they
//! are parsed and, in this slice, leave the base listing unchanged (documented
//! boundary — the marketplace catalog and per-plugin data sizing are a later
//! slice).
//!
//! Enabled state is derived from `settings.enabledPlugins` (id → bool). An
//! enabled plugin whose `@marketplace` is not in `known_marketplaces.json`
//! reports the same "failed to load / Marketplace <m> not found" pair the real
//! binary emits.

use serde_json::{Map, Value};

use crate::services::plugins::plugin_operations::{
    PluginOperationResult, assert_installable_scope, disable_all_plugins_op, disable_plugin_op,
    enable_plugin_op, uninstall_plugin_op,
};
use crate::utils::plugins::schemas::PluginScope;

const PLUGIN_HELP: &str = "Usage: cometix plugin|plugins [options] [command]\n\nManage CometixCode plugins\n\nOptions:\n  -h, --help                            Display help for command\n\nCommands:\n  configure [options] <plugin>          Show a plugin's options and which are\n                                        unset, or save values from stdin with\n                                        --values-stdin\n  details [options] <name>              Show a plugin's component inventory and\n                                        projected token cost\n  disable [options] [plugin]            Disable an enabled plugin\n  enable [options] <plugin>             Enable a disabled plugin\n  eval [options] [target]               Run eval cases (<eval dir>/**/case.yaml\n                                        or prompt.md + graders/*.md; the eval\n                                        dir is evals/ unless --eval-dir or the\n                                        manifest says otherwise) against a\n                                        plugin and report scored results. Target\n                                        is a path, a plugin name, or a\n                                        `plugin@marketplace` id — installed and\n                                        skills-dir plugins both resolve (and add\n                                        a no-plugin baseline arm). It loads the\n                                        plugin and runs its eval suite (prompts,\n                                        graders; scaffold scripts and real MCP\n                                        servers only when you opt in) on your\n                                        machine, as you: only evaluate plugins\n                                        you trust — the run's sandboxing limits\n                                        what a malicious plugin can reach but is\n                                        not a guarantee, and a bundled suite\n                                        passing is not a security vetting. The\n                                        first run in an untrusted plugin\n                                        directory asks you to confirm\n                                        (--trust-plugin answers for CI)\n  help [command]                        display help for command\n  init|new [options] <name>             Scaffold a new plugin at\n                                        ~/.claude/skills/<name>/ (auto-loads\n                                        next session as <name>@skills-dir)\n  install|i [options] <plugin>          Install a plugin from available\n                                        marketplaces (use plugin@marketplace for\n                                        specific marketplace)\n  list [options]                        List installed plugins\n  marketplace                           Manage CometixCode marketplaces\n  prune|autoremove [options]            Remove auto-installed dependencies that\n                                        are no longer needed\n  restore-set-aside [options] <plugin>  Give a plugin id back the options and\n                                        secrets set aside when a marketplace\n                                        your organization declares replaced\n                                        another source\n  tag [options] [path]                  Create a {name}--v{version} git tag for\n                                        a plugin release, validating that\n                                        plugin.json and any enclosing\n                                        marketplace entry agree\n  test [dir]                            Run a mod's tests\n  uninstall|remove [options] <plugin>   Uninstall an installed plugin\n  update [options] <plugin>             Update a plugin to the latest version\n                                        (restart required to apply)\n  validate [options] <path>             Validate a plugin or marketplace\n                                        manifest, or the skills, agents, and\n                                        commands in a directory";

const LIST_HELP: &str = "Usage: cometix plugin list [options]

List installed plugins

Options:
  --available           Include available plugins from marketplaces (requires
                        --json)
  --data-size [plugin]  Measure each installed plugin's saved data directory, or
                        only the named plugin's (requires --json)
  -h, --help            Display help for command
  --json                Output as JSON";

const ENABLE_HELP: &str = "Usage: cometix plugin enable [options] <plugin>

Enable a disabled plugin

Options:
  -h, --help           Display help for command
  --json               Print one machine-readable result line on stdout instead
                       of the human message (same exit codes)
  -s, --scope <scope>  Installation scope: user, project, local (default:
                       auto-detect)";

const DISABLE_HELP: &str = "Usage: cometix plugin disable [options] [plugin]

Disable an enabled plugin

Options:
  -a, --all            Disable all enabled plugins
  -h, --help           Display help for command
  --json               Print one machine-readable result line on stdout instead
                       of the human message (same exit codes)
  -s, --scope <scope>  Installation scope: user, project, local (default:
                       auto-detect)";

const UNINSTALL_HELP: &str = "Usage: cometix plugin uninstall|remove [options] <plugin>

Uninstall an installed plugin

Options:
  -h, --help           Display help for command
  --json               Print one machine-readable result line on stdout instead
                       of the human message (same exit codes; not with --prune)
  --keep-data          Preserve the plugin's persistent data directory
                       (~/.claude/plugins/data/{id}/)
  --prune              Also remove auto-installed dependencies that are no
                       longer needed (requires -y in non-interactive contexts)
  -s, --scope <scope>  Uninstall from scope: user, project, or local (default:
                       \"user\")
  -y, --yes            Skip the --prune confirmation prompt (required when input
                       or output is piped or redirected)";

const PRUNE_HELP: &str = "Usage: cometix plugin prune|autoremove [options]

Remove auto-installed dependencies that are no longer needed

Options:
  --dry-run            List what would be removed without removing
  -h, --help           Display help for command
  -s, --scope <scope>  Prune at scope: user, project, or local (default: \"user\")
  -y, --yes            Skip the confirmation prompt (required when input or
                       output is piped or redirected)";

#[derive(Debug, Clone, PartialEq)]
struct PluginRow {
    id: String,
    version: String,
    scope: String,
    enabled: bool,
    install_path: String,
    installed_at: Option<String>,
    last_updated: Option<String>,
    read_from_folder: Option<String>,
    folder_version: Option<String>,
    errors: Vec<String>,
    error_details: Vec<Value>,
    project_enabled: bool,
}

/// A 2.1.332 built-in plugin descriptor for `plugin list`. The official CLI
/// ships these as bundled plugins; this build exposes their listing descriptors
/// (bundled content not ported yet).
#[derive(Debug, Clone, PartialEq)]
struct BuiltinRow {
    id: String,
    enabled: bool,
    has_user_config: bool,
}

/// The 2.1.332 built-in plugin set, as `(name, has_userConfig)`, name without
/// the `@builtin` suffix.
const BUILTIN_PLUGINS: &[(&str, bool)] = &[
    ("cc-plugin-agents-md", true),
    ("cc-plugin-plugin-authoring", false),
    ("cc-plugin-privacy", false),
];

/// The `<name>@builtin` ids of the built-in plugins (for `disable --all`).
pub(crate) fn builtin_plugin_ids() -> Vec<String> {
    BUILTIN_PLUGINS
        .iter()
        .map(|(name, _)| format!("{name}@builtin"))
        .collect()
}

fn builtin_rows(enabled: &Value) -> Vec<BuiltinRow> {
    BUILTIN_PLUGINS
        .iter()
        .map(|(name, has_user_config)| BuiltinRow {
            id: format!("{name}@builtin"),
            // Built-ins default to enabled unless settings explicitly disable.
            enabled: !matches!(enabled.get(*name).or_else(|| enabled.get(&format!("{name}@builtin"))), Some(Value::Bool(false))),
            has_user_config: *has_user_config,
        })
        .collect()
}

impl PluginRow {
    fn status(&self) -> &'static str {
        if !self.enabled {
            "× disabled"
        } else if !self.errors.is_empty() {
            "× failed to load"
        } else {
            "√ enabled"
        }
    }
}

/// Maps to: CC `plugin list` commander entry. Returns `None` when argv is not
/// the `plugin`/`plugins` subcommand (so the caller's unimplemented guard and
/// other dispatch paths still own the rest of the plugin surface).
pub fn maybe_run_plugin_cli(argv: &[String]) -> Option<i32> {
    let index = argv
        .iter()
        .position(|arg| arg == "plugin" || arg == "plugins")?;
    let rest = &argv[index + 1..];
    match rest.first().map(String::as_str) {
        None => {
            // Bare `cometix plugin` prints help to stderr and exits 1 (official).
            eprintln!("{PLUGIN_HELP}");
            Some(1)
        }
        Some("-h") | Some("--help") => {
            println!("{PLUGIN_HELP}");
            Some(0)
        }
        Some("list") => Some(run_list(&rest[1..])),
        Some("enable") => Some(run_toggle("enable", &rest[1..])),
        Some("disable") => Some(run_toggle("disable", &rest[1..])),
        Some("uninstall") | Some("remove") => Some(run_uninstall(&rest[1..])),
        Some("init") | Some("new") => {
            Some(crate::commands::plugin_init_cli::run_plugin_init(&rest[1..]))
        }
        Some("install") | Some("i") => {
            Some(crate::commands::plugin_install_cli::run_plugin_install(&rest[1..]))
        }
        Some("update") => {
            Some(crate::commands::plugin_update_cli::run_plugin_update(&rest[1..]))
        }
        Some("configure") => {
            Some(crate::commands::plugin_configure_cli::run_plugin_configure(&rest[1..]))
        }
        Some("details") => {
            Some(crate::commands::plugin_details_cli::run_plugin_details(&rest[1..]))
        }
        Some("prune") | Some("autoremove") => Some(run_prune(&rest[1..])),
        Some("tag") => Some(crate::commands::plugin_tag_cli::run_plugin_tag(&rest[1..])),
        Some("validate") => {
            Some(crate::commands::plugin_validate_cli::run_plugin_validate(&rest[1..]))
        }
        Some("marketplace") => {
            crate::commands::plugin_marketplace_cli::run_plugin_marketplace(&rest[1..])
        }
        _ => None,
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

/// Maps to: CC `pluginOperations.ts#setPluginEnabledOp` CLI wrapper. Reuses the
/// already-ported enable/disable operations; this function only owns argument
/// parsing, the tokio runtime, and the human/`--json` output contract.
fn run_toggle(kind: &str, args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{}", if kind == "enable" { ENABLE_HELP } else { DISABLE_HELP });
        return 0;
    }

    let mut json = false;
    let mut all = false;
    let mut scope_arg: Option<String> = None;
    let mut plugin: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "-a" | "--all" if kind == "disable" => all = true,
            "-a" | "--all" => {
                eprintln!("error: unknown option '{arg}'");
                return 1;
            }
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
                    eprintln!("error: too many arguments for 'plugin {kind}'. Expected 1 argument but got 2.");
                    return 1;
                }
                plugin = Some(arg.clone());
            }
        }
        index += 1;
    }

    let scope = match scope_arg.as_deref().map(assert_installable_scope).transpose() {
        Ok(scope) => scope,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };

    let result = if kind == "disable" && all {
        block_on(disable_all_plugins_op())
    } else if kind == "enable" {
        let Some(plugin) = plugin.as_deref() else {
            eprintln!("error: missing required argument 'plugin'");
            return 1;
        };
        block_on(enable_plugin_op(plugin, scope))
    } else {
        let Some(plugin) = plugin.as_deref() else {
            eprintln!("Please specify a plugin name or use --all to disable all plugins");
            return 1;
        };
        block_on(disable_plugin_op(plugin, scope))
    };

    let result = match result {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };

    let input = plugin.as_deref().unwrap_or("");
    let (stdout, stderr, code) = toggle_output(kind, input, all, &result, json);
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    code
}

/// Maps to: CC `plugin uninstall|remove` CLI wrapper. Reuses the ported
/// `uninstall_plugin_op`; owns argument parsing, runtime, and output contract.
fn run_uninstall(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{UNINSTALL_HELP}");
        return 0;
    }
    let mut json = false;
    let mut keep_data = false;
    let mut prune = false;
    let mut scope_arg: Option<String> = None;
    let mut plugin: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--keep-data" => keep_data = true,
            "--prune" => prune = true,
            "-y" | "--yes" => {}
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
                    eprintln!("error: too many arguments for 'plugin uninstall'. Expected 1 argument but got 2.");
                    return 1;
                }
                plugin = Some(arg.clone());
            }
        }
        index += 1;
    }

    let scope = match scope_arg.as_deref().map(assert_installable_scope).transpose() {
        Ok(scope) => scope.unwrap_or(PluginScope::User),
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let Some(plugin) = plugin.as_deref() else {
        eprintln!("error: missing required argument 'plugin'");
        return 1;
    };
    let result = match block_on(uninstall_plugin_op(plugin, scope, !keep_data)) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let (stdout, stderr, code) =
        uninstall_output(plugin, scope, keep_data, prune, &result, json);
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    code
}

/// Pure result → output mapping for `plugin uninstall`.
fn uninstall_output(
    input: &str,
    requested_scope: PluginScope,
    kept_data: bool,
    prune: bool,
    result: &PluginOperationResult,
    json: bool,
) -> (String, String, i32) {
    if result.success {
        let scope = result.scope.unwrap_or(requested_scope);
        let scope_s = scope_str(scope);
        let note = result
            .stderr_note
            .clone()
            .map(|text| format!("{text}\n"))
            .unwrap_or_default();
        if json {
            let id = result.plugin_id.as_deref().unwrap_or(input).to_string();
            let mut object = Map::new();
            object.insert("command".to_string(), Value::String("uninstall".to_string()));
            object.insert("outcome".to_string(), Value::String("ok".to_string()));
            object.insert("plugin".to_string(), Value::String(id.clone()));
            object.insert("pluginId".to_string(), Value::String(id));
            object.insert("scope".to_string(), Value::String(scope_s.to_string()));
            object.insert("keptData".to_string(), Value::Bool(kept_data));
            object.insert("message".to_string(), Value::String(result.message.clone()));
            let line = serde_json::to_string(&Value::Object(object)).unwrap_or_default();
            (format!("{line}\n"), String::new(), 0)
        } else {
            let mut out = format!("√ {}\n", result.message);
            if prune {
                out.push_str(&format!(
                    "Nothing to prune (no auto-installed plugins at {scope_s} scope).\n"
                ));
            }
            out.push_str(&note);
            (out, String::new(), 0)
        }
    } else {
        let human = format!("× Failed to uninstall plugin \"{input}\": {}\n", result.message);
        if json {
            let mut object = Map::new();
            object.insert("command".to_string(), Value::String("uninstall".to_string()));
            object.insert("outcome".to_string(), Value::String("failed".to_string()));
            object.insert("plugin".to_string(), Value::String(input.to_string()));
            object.insert(
                "scope".to_string(),
                Value::String(scope_str(requested_scope).to_string()),
            );
            object.insert("message".to_string(), Value::String(result.message.clone()));
            let failure_code = if result.message.contains("not found in installed plugins") {
                "not_installed"
            } else {
                "error"
            };
            object.insert("failureCode".to_string(), Value::String(failure_code.to_string()));
            let line = serde_json::to_string(&Value::Object(object)).unwrap_or_default();
            (format!("{line}\n"), human, 1)
        } else {
            (String::new(), human, 1)
        }
    }
}

fn prune_message(scope: PluginScope) -> String {
    format!(
        "Nothing to prune (no auto-installed plugins at {} scope).",
        scope_str(scope)
    )
}

/// Maps to: CC `plugin prune|autoremove`. This build has no plugin-dependency
/// auto-install chain, so there are never auto-installed plugins to prune; the
/// command correctly reports that. `--dry-run`/`-y` are accepted no-ops.
fn run_prune(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{PRUNE_HELP}");
        return 0;
    }
    let mut scope_arg: Option<String> = None;
    let mut dry_run = false;
    let mut yes = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "-y" | "--yes" => yes = true,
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
            _ => {}
        }
        index += 1;
    }
    let scope = match scope_arg.as_deref().map(assert_installable_scope).transpose() {
        Ok(scope) => scope.unwrap_or(PluginScope::User),
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let scope_s = scope_str(scope);
    let project_path = matches!(scope, PluginScope::Project | PluginScope::Local)
        .then(|| crate::bootstrap::state::get_original_cwd().display().to_string());
    // Auto-installed entries at this scope that no installed plugin still needs.
    let auto_entries: Vec<(String, String)> = {
        let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
        let guard = installed.lock().unwrap();
        let mut out = Vec::new();
        if let Some(plugins) = guard.get("plugins").and_then(Value::as_object) {
            for (id, installs) in plugins {
                let Some(entry) = installs
                    .as_array()
                    .and_then(|entries| {
                        entries.iter().find(|entry| entry["scope"].as_str() == Some(scope_s))
                    })
                else {
                    continue;
                };
                if entry["auto"] != Value::Bool(true) {
                    continue;
                }
                let version = entry["version"].as_str().unwrap_or("unknown").to_string();
                out.push((id.clone(), version));
            }
        }
        out
    };
    let candidates: Vec<(String, String)> = auto_entries
        .into_iter()
        .filter(|(id, _)| {
            crate::services::plugins::plugin_operations::reverse_dependents_from_disk(id).is_empty()
        })
        .collect();
    if candidates.is_empty() {
        println!("{}", prune_message(scope));
        return 0;
    }
    let count = candidates.len();
    let noun = if count == 1 { "plugin" } else { "plugins" };
    if dry_run || !yes {
        println!("{count} auto-installed {noun} no longer needed at {scope_s} scope:");
        for (id, version) in &candidates {
            println!("  {id} ({version})");
        }
        if dry_run {
            return 0;
        }
        println!("Not a TTY — run `cometix plugin prune -y` to remove.");
        return 0;
    }
    // Remove the orphaned auto-installed plugins.
    let source = match scope {
        PluginScope::Project => crate::utils::settings::SettingSource::Project,
        PluginScope::Local => crate::utils::settings::SettingSource::Local,
        _ => crate::utils::settings::SettingSource::User,
    };
    if let Some(entries) = crate::utils::settings::get_enabled_plugins_raw(source) {
        let mut updated = entries.clone();
        for (id, _) in &candidates {
            updated.insert(id.clone(), Value::Null);
        }
        let _ = crate::utils::settings::update_settings_for_source(
            source,
            &Map::from_iter([("enabledPlugins".into(), Value::Object(updated))]),
        );
    }
    for (id, _) in &candidates {
        let _ = crate::utils::plugins::installed_plugins_manager::remove_plugin_installation(
            id,
            scope,
            project_path.as_deref(),
        );
        crate::utils::plugins::plugin_options_storage::delete_plugin_options(id);
        block_on(crate::utils::plugins::plugin_directories::delete_plugin_data_dir(id));
    }
    crate::utils::plugins::cache_utils::clear_all_caches();
    let names: Vec<String> = candidates
        .iter()
        .map(|(id, _)| id.split('@').next().unwrap_or(id).to_string())
        .collect();
    println!(
        "Removed {count} auto-installed {noun}: {}",
        names.join(", ")
    );
    0
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("plugin command runtime");
    // `disable` awaits `load_all_plugins`, whose detached work resolves the
    // process runtime handle. Publish ours when the interactive launch has not
    // already done so (this CLI path runs before `main::run`).
    if crate::utils::process_runtime::runtime_handle_for_detached_work().is_none() {
        crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    }
    runtime.block_on(future)
}

/// Pure result → (stdout, stderr, exit code) mapping so it can be unit tested.
fn toggle_output(
    kind: &str,
    input: &str,
    all: bool,
    result: &PluginOperationResult,
    json: bool,
) -> (String, String, i32) {
    if result.success {
        if json {
            let mut object = Map::new();
            object.insert("command".to_string(), Value::String(kind.to_string()));
            object.insert("outcome".to_string(), Value::String("ok".to_string()));
            if all {
                object.insert("all".to_string(), Value::Bool(true));
            } else {
                let id = result.plugin_id.as_deref().unwrap_or(input).to_string();
                object.insert("plugin".to_string(), Value::String(id.clone()));
                object.insert("pluginId".to_string(), Value::String(id));
                object.insert(
                    "scope".to_string(),
                    Value::String(scope_str(result.scope.unwrap_or(PluginScope::User)).to_string()),
                );
            }
            object.insert("message".to_string(), Value::String(result.message.clone()));
            let line = serde_json::to_string(&Value::Object(object)).unwrap_or_default();
            (format!("{line}\n"), String::new(), 0)
        } else {
            (format!("√ {}\n", result.message), String::new(), 0)
        }
    } else {
        let human = format!("× Failed to {kind} plugin \"{input}\": {}\n", result.message);
        if json {
            let mut object = Map::new();
            object.insert("command".to_string(), Value::String(kind.to_string()));
            object.insert("outcome".to_string(), Value::String("failed".to_string()));
            if all {
                object.insert("all".to_string(), Value::Bool(true));
            } else {
                object.insert("plugin".to_string(), Value::String(input.to_string()));
            }
            object.insert("message".to_string(), Value::String(result.message.clone()));
            if result.message.contains("is already enabled")
                || result.message.contains("is already disabled")
            {
                object.insert(
                    "failureCode".to_string(),
                    Value::String("already_in_goal_state".to_string()),
                );
                object.insert("alreadyInGoalState".to_string(), Value::Bool(true));
            }
            let line = serde_json::to_string(&Value::Object(object)).unwrap_or_default();
            (format!("{line}\n"), human, 1)
        } else {
            (String::new(), human, 1)
        }
    }
}

fn run_list(args: &[String]) -> i32 {
    let mut json = false;
    let mut data_size_requested = false;
    let mut data_size_filter: Option<String> = None;
    let mut available_requested = false;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{LIST_HELP}");
                return 0;
            }
            "--json" => json = true,
            // `--available` only changes `--json` (the `{installed, available}`
            // envelope); without `--json` it is ignored.
            "--available" => available_requested = true,
            "--data-size" => {
                data_size_requested = true;
                if let Some(next) = args.get(index + 1).filter(|next| !next.starts_with('-')) {
                    data_size_filter = Some(next.clone());
                    index += 1;
                }
            }
            other if other.starts_with("--data-size=") => {
                data_size_requested = true;
                data_size_filter = Some(other["--data-size=".len()..].to_string());
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {}
        }
        index += 1;
    }

    let mut rows = collect_rows();
    let enabled_settings = enabled_plugins_map();
    let builtins = builtin_rows(&enabled_settings);
    // Enrich rows with the source-folder path/version (2.1.332 `Read from`).
    let enrich = block_on(enrich_folders(&rows));
    for (row, (read_from, folder_version)) in rows.iter_mut().zip(enrich) {
        row.read_from_folder = read_from;
        row.folder_version = folder_version;
    }
    // `--data-size` only affects `--json` (matches the official contract).
    let data_sizes = if data_size_requested && json {
        let mut sizes = std::collections::HashMap::new();
        for row in &rows {
            if data_size_filter.as_ref().is_some_and(|filter| filter != &row.id) {
                continue;
            }
            if let Ok(Some(size)) =
                block_on(crate::utils::plugins::plugin_directories::get_plugin_data_dir_size(&row.id))
            {
                sizes.insert(row.id.clone(), size);
            }
        }
        Some(sizes)
    } else {
        None
    };

    if json {
        if available_requested {
            let available = block_on(collect_available());
            println!(
                "{}",
                render_available(&rows, &builtins, data_sizes.as_ref(), &available)
            );
        } else {
            println!("{}", render_json(&rows, &builtins, data_sizes.as_ref()));
        }
    } else {
        print!("{}", render_text(&rows, &builtins));
    }
    0
}

/// For each installed plugin, resolve its marketplace source folder (for local
/// directory sources) → `(readFromFolder, folderVersion)`. Network sources yield
/// `None` for both.
async fn enrich_folders(rows: &[PluginRow]) -> Vec<(Option<String>, Option<String>)> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut read_from = None;
        let mut folder_version = None;
        if let Some(info) =
            crate::utils::plugins::marketplace_manager::get_plugin_by_id(&row.id).await
            && let Some(source) = info.entry.get("source").and_then(Value::as_str)
            && let Some(location) = info
                .marketplace_install_location
                .as_ref()
                .and_then(Value::as_str)
        {
            let joined = std::path::Path::new(location).join(source);
            let path = std::fs::canonicalize(&joined)
                .map(|p| {
                    let s = p.to_string_lossy().into_owned();
                    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
                })
                .unwrap_or_else(|_| joined.to_string_lossy().into_owned());
            if let Ok(text) =
                std::fs::read_to_string(joined.join(".claude-plugin").join("plugin.json"))
                && let Ok(manifest) = serde_json::from_str::<Value>(&text)
            {
                folder_version = manifest
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            read_from = Some(path);
        }
        out.push((read_from, folder_version));
    }
    out
}

fn collect_rows() -> Vec<PluginRow> {
    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let installed = installed.lock().unwrap().clone();
    let enabled = enabled_plugins_map();
    let known = known_marketplace_names();
    let mut rows = build_rows(&installed, &enabled, &known);
    // `projectEnabled` reflects the project-scope settings specifically.
    let project_enabled = crate::utils::settings::get_enabled_plugins_raw(
        crate::utils::settings::SettingSource::Project,
    )
    .unwrap_or_default();
    for row in &mut rows {
        row.project_enabled = project_enabled.get(&row.id) == Some(&Value::Bool(true));
    }
    rows
}

/// Merge `enabledPlugins` from the editable settings files (user → project →
/// local), read raw from disk. Reading through the settings loader dropped the
/// user file's `enabledPlugins` once `extraKnownMarketplaces` was present, so an
/// installed+enabled plugin was listed as disabled; reading the files directly
/// avoids that and mirrors what enable/disable write.
fn enabled_plugins_map() -> Value {
    let mut paths = Vec::new();
    paths.push(
        crate::utils::env_utils::get_claude_config_home_dir().join("settings.json"),
    );
    if let Ok(cwd) = std::env::current_dir() {
        paths.push(cwd.join(".claude").join("settings.json"));
        paths.push(cwd.join(".claude").join("settings.local.json"));
    }
    let mut merged = serde_json::Map::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(serde_json::Value::Object(object)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(entries) = object.get("enabledPlugins").and_then(Value::as_object) {
            for (key, value) in entries {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(merged)
}

fn known_marketplace_names() -> std::collections::HashSet<String> {
    let path = crate::utils::plugins::plugin_directories::get_plugins_directory()
        .join("known_marketplaces.json");
    let mut names = std::collections::HashSet::new();
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text)
    {
        names.extend(map.keys().cloned());
    }
    names
}

fn plugin_enabled(enabled: &Value, id: &str) -> bool {
    enabled
        .get(id)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn split_marketplace(id: &str) -> Option<&str> {
    id.split_once('@').map(|(_, marketplace)| marketplace)
}

/// Pure builder so listing can be unit tested without touching the filesystem.
fn build_rows(
    installed: &Value,
    enabled: &Value,
    known_marketplaces: &std::collections::HashSet<String>,
) -> Vec<PluginRow> {
    let Some(plugins) = installed.get("plugins").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut ids: Vec<&String> = plugins.keys().collect();
    ids.sort();

    let mut rows = Vec::new();
    for id in ids {
        let Some(first) = plugins
            .get(id)
            .and_then(Value::as_array)
            .and_then(|installs| installs.first())
        else {
            continue;
        };
        let version = first
            .get("version")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let scope = first
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("user")
            .to_string();
        let install_path = first
            .get("installPath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let installed_at = first
            .get("installedAt")
            .and_then(Value::as_str)
            .map(str::to_string);
        let last_updated = first
            .get("lastUpdated")
            .and_then(Value::as_str)
            .map(str::to_string);

        let is_enabled = plugin_enabled(enabled, id);
        let mut errors = Vec::new();
        let mut error_details = Vec::new();
        if is_enabled
            && let Some(marketplace) = split_marketplace(id)
            && !known_marketplaces.contains(marketplace)
        {
            errors.push(format!("Marketplace {marketplace} not found"));
            error_details.push(serde_json::json!({
                "type": "marketplace-not-found",
                "marketplace": marketplace,
            }));
        }

        rows.push(PluginRow {
            id: id.clone(),
            version,
            scope,
            enabled: is_enabled,
            install_path,
            installed_at,
            last_updated,
            read_from_folder: None,
            folder_version: None,
            errors,
            error_details,
            project_enabled: false,
        });
    }
    rows
}

fn render_text(rows: &[PluginRow], builtins: &[BuiltinRow]) -> String {
    let mut out = String::new();
    if !rows.is_empty() {
        out.push_str("Installed plugins:\n");
        for row in rows {
            out.push_str(&format!("\n  > {}\n", row.id));
            out.push_str(&format!("    Version: {}\n", row.version));
            if let Some(read_from) = &row.read_from_folder {
                out.push_str(&format!("    Read from: {read_from}\n"));
            }
            out.push_str(&format!("    Scope: {}\n", row.scope));
            out.push_str(&format!("    Status: {}\n", row.status()));
            for error in &row.errors {
                out.push_str(&format!("    Error: {error}\n"));
            }
        }
        out.push('\n');
    }
    out.push_str("Built-in plugins:\n");
    for builtin in builtins {
        let status = if builtin.enabled {
            "√ enabled"
        } else {
            "× disabled"
        };
        out.push_str(&format!("\n  > {}\n    Status: {status}\n", builtin.id));
    }
    out.push('\n');
    out
}

fn row_to_value(
    row: &PluginRow,
    data_sizes: Option<&std::collections::HashMap<String, crate::utils::plugins::plugin_directories::PluginDataDirSize>>,
) -> Value {
    // `preserve_order` keeps insertion order in the serialized object.
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(row.id.clone()));
    object.insert("version".to_string(), Value::String(row.version.clone()));
    object.insert("scope".to_string(), Value::String(row.scope.clone()));
    object.insert("enabled".to_string(), Value::Bool(row.enabled));
    object.insert(
        "installPath".to_string(),
        Value::String(row.install_path.clone()),
    );
    if let Some(read_from) = &row.read_from_folder {
        object.insert("readFromFolder".to_string(), Value::String(read_from.clone()));
    }
    if let Some(folder_version) = &row.folder_version {
        object.insert(
            "folderVersion".to_string(),
            Value::String(folder_version.clone()),
        );
    }
    if let Some(installed_at) = &row.installed_at {
        object.insert(
            "installedAt".to_string(),
            Value::String(installed_at.clone()),
        );
    }
    if let Some(last_updated) = &row.last_updated {
        object.insert(
            "lastUpdated".to_string(),
            Value::String(last_updated.clone()),
        );
    }
    if !row.errors.is_empty() {
        object.insert(
            "errors".to_string(),
            Value::Array(row.errors.iter().cloned().map(Value::String).collect()),
        );
    }
    if !row.error_details.is_empty() {
        object.insert(
            "errorDetails".to_string(),
            Value::Array(row.error_details.clone()),
        );
    }
    object.insert(
        "projectEnabled".to_string(),
        Value::Bool(row.project_enabled),
    );
    if let Some(size) = data_sizes.and_then(|sizes| sizes.get(&row.id)) {
        let mut data_size = Map::new();
        data_size.insert("bytes".to_string(), Value::Number(size.bytes.into()));
        data_size.insert("human".to_string(), Value::String(size.human.clone()));
        object.insert("dataDirSize".to_string(), Value::Object(data_size));
    }
    Value::Object(object)
}

fn builtin_to_value(builtin: &BuiltinRow) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(builtin.id.clone()));
    object.insert("version".to_string(), Value::String("unknown".to_string()));
    object.insert("scope".to_string(), Value::String("user".to_string()));
    object.insert("enabled".to_string(), Value::Bool(builtin.enabled));
    if builtin.has_user_config {
        object.insert("hasUserConfig".to_string(), Value::Bool(true));
    }
    Value::Object(object)
}

fn render_json(
    rows: &[PluginRow],
    builtins: &[BuiltinRow],
    data_sizes: Option<&std::collections::HashMap<String, crate::utils::plugins::plugin_directories::PluginDataDirSize>>,
) -> String {
    let mut array: Vec<Value> = rows.iter().map(|row| row_to_value(row, data_sizes)).collect();
    array.extend(builtins.iter().map(builtin_to_value));
    serde_json::to_string_pretty(&Value::Array(array)).unwrap_or_else(|_| "[]".to_string())
}

/// The `--json --available` envelope: `{installed, available}`.
fn render_available(
    rows: &[PluginRow],
    builtins: &[BuiltinRow],
    data_sizes: Option<&std::collections::HashMap<String, crate::utils::plugins::plugin_directories::PluginDataDirSize>>,
    available: &[Value],
) -> String {
    let mut installed: Vec<Value> = rows.iter().map(|row| row_to_value(row, data_sizes)).collect();
    installed.extend(builtins.iter().map(builtin_to_value));
    let mut object = Map::new();
    object.insert("installed".to_string(), Value::Array(installed));
    object.insert("available".to_string(), Value::Array(available.to_vec()));
    serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_else(|_| "{}".to_string())
}

/// Available plugins across configured marketplaces (from each marketplace's
/// catalog). Only directory/local marketplaces are fully exercised locally.
async fn collect_available() -> Vec<Value> {
    let installed_ids: std::collections::HashSet<String> = {
        let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
        let guard = installed.lock().unwrap();
        guard
            .get("plugins")
            .and_then(Value::as_object)
            .map(|plugins| plugins.keys().cloned().collect())
            .unwrap_or_default()
    };
    let mut names: Vec<String> = known_marketplace_names().into_iter().collect();
    names.sort();
    let mut out = Vec::new();
    for marketplace in &names {
        let Ok(data) =
            crate::utils::plugins::marketplace_manager::get_marketplace(marketplace.as_str()).await
        else {
            continue;
        };
        let Some(plugins) = data.get("plugins").and_then(Value::as_array) else {
            continue;
        };
        for plugin in plugins {
            let name = plugin
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let plugin_id = format!("{name}@{marketplace}");
            // `available` means "not already installed".
            if installed_ids.contains(&plugin_id) {
                continue;
            }
            let mut object = Map::new();
            object.insert("pluginId".to_string(), Value::String(plugin_id));
            object.insert("name".to_string(), Value::String(name.clone()));
            if let Some(description) = plugin.get("description") {
                object.insert("description".to_string(), description.clone());
            }
            object.insert(
                "marketplaceName".to_string(),
                Value::String(marketplace.clone()),
            );
            if let Some(source) = plugin.get("source") {
                object.insert("source".to_string(), source.clone());
            }
            out.push(Value::Object(object));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn installed(plugins: Value) -> Value {
        serde_json::json!({ "version": 2, "plugins": plugins })
    }

    #[test]
    fn empty_listing_matches_official_copy() {
        let rows = build_rows(&installed(serde_json::json!({})), &Value::Null, &HashSet::new());
        assert!(rows.is_empty());
        let builtins = builtin_rows(&Value::Null);
        assert_eq!(
            render_text(&rows, &builtins),
            "Built-in plugins:\n\n  > cc-plugin-agents-md@builtin\n    Status: \u{221a} enabled\n\n  > cc-plugin-plugin-authoring@builtin\n    Status: \u{221a} enabled\n\n  > cc-plugin-privacy@builtin\n    Status: \u{221a} enabled\n\n"
        );
        let json: Value = serde_json::from_str(&render_json(&rows, &builtins, None)).unwrap();
        let arr = json.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0]["id"], "cc-plugin-agents-md@builtin");
        assert_eq!(arr[0]["version"], "unknown");
        assert_eq!(arr[0]["hasUserConfig"], true);
        assert_eq!(arr[2]["id"], "cc-plugin-privacy@builtin");
        assert!(arr[2].get("hasUserConfig").is_none());
    }

    #[test]
    fn disabled_and_failed_rows_render_official_text() {
        let data = installed(serde_json::json!({
            "alpha@mkt": [{ "scope": "project", "installPath": "C:/cache/alpha", "installedAt": "2026-02-02T00:00:00.000Z" }],
            "demo@mymkt": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        let enabled = serde_json::json!({ "demo@mymkt": true, "alpha@mkt": false });
        let rows = build_rows(&data, &enabled, &HashSet::new());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "alpha@mkt");
        assert_eq!(rows[0].version, "unknown");
        assert_eq!(rows[0].status(), "\u{00d7} disabled");
        assert_eq!(rows[1].id, "demo@mymkt");
        assert_eq!(rows[1].status(), "\u{00d7} failed to load");
        assert_eq!(rows[1].errors, vec!["Marketplace mymkt not found".to_string()]);
        let text = render_text(&rows, &[]);
        assert!(text.starts_with("Installed plugins:\n\n  > alpha@mkt\n"));
        assert!(text.contains("Status: \u{00d7} disabled"));
        assert!(text.contains("Marketplace mymkt not found"));
        assert!(text.contains("Built-in plugins:"));
    }

    #[test]
    fn json_keeps_official_field_order_and_errors() {
        let data = installed(serde_json::json!({
            "demo@mymkt": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        let enabled = serde_json::json!({ "demo@mymkt": true });
        let rows = build_rows(&data, &enabled, &HashSet::new());
        let json = render_json(&rows, &[], None);
        let id_pos = json.find("\"id\"").unwrap();
        let version_pos = json.find("\"version\"").unwrap();
        let scope_pos = json.find("\"scope\"").unwrap();
        let enabled_pos = json.find("\"enabled\"").unwrap();
        let path_pos = json.find("\"installPath\"").unwrap();
        let installed_pos = json.find("\"installedAt\"").unwrap();
        let project_pos = json.find("\"projectEnabled\"").unwrap();
        assert!(id_pos < version_pos && version_pos < scope_pos && scope_pos < enabled_pos);
        assert!(enabled_pos < path_pos && path_pos < installed_pos && installed_pos < project_pos);
        assert!(json.contains("\"errorDetails\""));
        assert!(json.contains("\"type\": \"marketplace-not-found\""));
    }

    #[test]
    fn enabled_plugin_with_known_marketplace_is_enabled() {
        let data = installed(serde_json::json!({
            "demo@mymkt": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        let enabled = serde_json::json!({ "demo@mymkt": true });
        let known: HashSet<String> = ["mymkt".to_string()].into_iter().collect();
        let rows = build_rows(&data, &enabled, &known);
        assert_eq!(rows[0].status(), "\u{221a} enabled");
        assert!(rows[0].errors.is_empty());
    }

    fn ok_result(message: &str, id: &str, scope: PluginScope) -> PluginOperationResult {
        PluginOperationResult {
            success: true,
            message: message.to_string(),
            plugin_id: Some(id.to_string()),
            plugin_name: Some(id.split('@').next().unwrap_or(id).to_string()),
            scope: Some(scope),
            reverse_dependents: None,
            stderr_note: None,
        }
    }

    fn fail_result(message: &str) -> PluginOperationResult {
        PluginOperationResult {
            success: false,
            message: message.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn toggle_success_human_and_json_output() {
        let result = ok_result(
            "Successfully enabled plugin: demo (scope: user)",
            "demo@market",
            PluginScope::User,
        );
        let (out, err, code) = toggle_output("enable", "demo@market", false, &result, false);
        assert_eq!(out, "√ Successfully enabled plugin: demo (scope: user)\n");
        assert_eq!(err, "");
        assert_eq!(code, 0);

        let (out, err, code) = toggle_output("enable", "demo@market", false, &result, true);
        assert_eq!(err, "");
        assert_eq!(code, 0);
        assert!(out.contains("\"command\":\"enable\""));
        assert!(out.contains("\"outcome\":\"ok\""));
        assert!(out.contains("\"plugin\":\"demo@market\""));
        assert!(out.contains("\"pluginId\":\"demo@market\""));
        assert!(out.contains("\"scope\":\"user\""));
        // Field order: command before outcome before plugin before message.
        let c = out.find("\"command\"").unwrap();
        let o = out.find("\"outcome\"").unwrap();
        let p = out.find("\"plugin\"").unwrap();
        let m = out.find("\"message\"").unwrap();
        assert!(c < o && o < p && p < m);
    }

    #[test]
    fn toggle_already_state_failure_human_and_json() {
        let result = fail_result("Plugin \"a@m\" is already enabled");
        let (out, err, code) = toggle_output("enable", "a@m", false, &result, false);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "× Failed to enable plugin \"a@m\": Plugin \"a@m\" is already enabled\n"
        );
        assert_eq!(code, 1);

        let (out, err, code) = toggle_output("enable", "a@m", false, &result, true);
        assert_eq!(code, 1);
        assert!(out.contains("\"outcome\":\"failed\""));
        assert!(out.contains("\"failureCode\":\"already_in_goal_state\""));
        assert!(out.contains("\"alreadyInGoalState\":true"));
        assert!(err.starts_with("× Failed to enable plugin \"a@m\":"));
    }

    #[test]
    fn toggle_all_json_ok_shape() {
        let result = PluginOperationResult {
            success: true,
            message: "Disabled 2 plugins".to_string(),
            ..Default::default()
        };
        let (out, err, code) = toggle_output("disable", "", true, &result, true);
        assert_eq!(err, "");
        assert_eq!(code, 0);
        assert!(out.contains("\"command\":\"disable\""));
        assert!(out.contains("\"outcome\":\"ok\""));
        assert!(out.contains("\"all\":true"));
        assert!(out.contains("\"message\":\"Disabled 2 plugins\""));
    }

    #[test]
    fn available_envelope_has_installed_and_available() {
        let rows: Vec<PluginRow> = Vec::new();
        let avail = vec![serde_json::json!({
            "pluginId": "foo@mymkt",
            "name": "foo",
            "description": "Foo plugin",
            "marketplaceName": "mymkt",
            "source": "./foo"
        })];
        let rendered = render_available(&rows, &[], None, &avail);
        let v: Value = serde_json::from_str(&rendered).unwrap();
        assert!(v["installed"].as_array().unwrap().is_empty());
        assert_eq!(v["available"].as_array().unwrap().len(), 1);
        assert_eq!(v["available"][0]["pluginId"], "foo@mymkt");
    }

    #[test]
    fn prune_message_matches_official_copy() {
        assert_eq!(
            prune_message(PluginScope::User),
            "Nothing to prune (no auto-installed plugins at user scope)."
        );
        assert_eq!(
            prune_message(PluginScope::Project),
            "Nothing to prune (no auto-installed plugins at project scope)."
        );
    }

    #[test]
    fn uninstall_output_human_json_and_failure() {
        let ok = ok_result(
            "Successfully uninstalled plugin: demo (scope: user)",
            "demo@market",
            PluginScope::User,
        );
        let (out, err, code) =
            uninstall_output("demo@market", PluginScope::User, false, false, &ok, false);
        assert_eq!(out, "√ Successfully uninstalled plugin: demo (scope: user)\n");
        assert_eq!(err, "");
        assert_eq!(code, 0);

        let (out, err, code) =
            uninstall_output("demo@market", PluginScope::User, true, false, &ok, true);
        assert_eq!(err, "");
        assert_eq!(code, 0);
        assert!(out.contains("\"command\":\"uninstall\""));
        assert!(out.contains("\"outcome\":\"ok\""));
        assert!(out.contains("\"keptData\":true"));
        // Order: command < ... < keptData < message
        assert!(out.find("\"command\"").unwrap() < out.find("\"keptData\"").unwrap());
        assert!(out.find("\"keptData\"").unwrap() < out.find("\"message\"").unwrap());

        // --prune appends the (empty) prune line to the human output.
        let (out, _, _) =
            uninstall_output("demo@market", PluginScope::User, false, true, &ok, false);
        assert!(out.contains(
            "Nothing to prune (no auto-installed plugins at user scope).\n"
        ));

        let fail = fail_result("Plugin \"nope@x\" not found in installed plugins");
        let (out, err, code) =
            uninstall_output("nope@x", PluginScope::User, false, false, &fail, false);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "× Failed to uninstall plugin \"nope@x\": Plugin \"nope@x\" not found in installed plugins\n"
        );
        assert_eq!(code, 1);
    }
}
