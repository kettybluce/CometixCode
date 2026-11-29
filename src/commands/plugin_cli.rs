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

const PLUGIN_HELP: &str = "Usage: cometix plugin|plugins [options] [command]

Manage CometixCode plugins

Options:
  -h, --help                           Display help for command

Commands:
  configure [options] <plugin>         Show a plugin's options and which are
                                       unset, or save values from stdin with
                                       --values-stdin
  details [options] <name>             Show a plugin's component inventory and
                                       projected token cost
  disable [options] [plugin]           Disable an enabled plugin
  enable [options] <plugin>            Enable a disabled plugin
  init|new [options] <name>            Scaffold a new plugin
  install|i [options] <plugin>         Install a plugin from available
                                       marketplaces
  list [options]                       List installed plugins
  marketplace                          Manage CometixCode marketplaces
  prune|autoremove [options]           Remove auto-installed dependencies that
                                       are no longer needed
  tag [options] [path]                 Create a {name}--v{version} git tag
  test [dir]                           Run a mod's tests
  uninstall|remove [options] <plugin>  Uninstall an installed plugin
  update [options] <plugin>            Update a plugin to the latest version
  validate [options] <path>            Validate a plugin or marketplace manifest
  help [command]                       display help for command";

const LIST_HELP: &str = "Usage: cometix plugin list [options]

List installed plugins

Options:
  --available           Include available plugins from marketplaces (requires
                        --json)
  --data-size [plugin]  Measure each installed plugin's saved data directory, or
                        only the named plugin's (requires --json)
  -h, --help            Display help for command
  --json                Output as JSON";

#[derive(Debug, Clone, PartialEq)]
struct PluginRow {
    id: String,
    version: String,
    scope: String,
    enabled: bool,
    install_path: String,
    installed_at: Option<String>,
    errors: Vec<String>,
    error_details: Vec<Value>,
    project_enabled: bool,
}

impl PluginRow {
    fn status(&self) -> &'static str {
        if !self.enabled {
            "× disabled"
        } else if !self.errors.is_empty() {
            "× failed to load"
        } else {
            "✓ enabled"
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
        None | Some("-h") | Some("--help") => {
            println!("{PLUGIN_HELP}");
            Some(0)
        }
        Some("list") => Some(run_list(&rest[1..])),
        _ => None,
    }
}

fn run_list(args: &[String]) -> i32 {
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{LIST_HELP}");
                return 0;
            }
            "--json" => json = true,
            // Accepted; only affect --json upstream and are a later slice.
            "--available" => {}
            "--data-size" => {}
            other if other.starts_with("--data-size=") => {}
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {}
        }
    }

    let rows = collect_rows();
    if json {
        println!("{}", render_json(&rows));
    } else {
        print!("{}", render_text(&rows));
    }
    0
}

fn collect_rows() -> Vec<PluginRow> {
    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let installed = installed.lock().unwrap().clone();
    let enabled = crate::utils::settings::get_initial_settings()
        .enabled_plugins
        .unwrap_or(Value::Null);
    let known = known_marketplace_names();
    build_rows(&installed, &enabled, &known)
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
            errors,
            error_details,
            project_enabled: false,
        });
    }
    rows
}

fn render_text(rows: &[PluginRow]) -> String {
    if rows.is_empty() {
        return "No plugins installed. Use `cometix plugin install` to install a plugin.\n"
            .to_string();
    }
    let mut out = String::from("Installed plugins:\n");
    for row in rows {
        out.push_str(&format!("\n  > {}\n", row.id));
        out.push_str(&format!("    Version: {}\n", row.version));
        out.push_str(&format!("    Scope: {}\n", row.scope));
        out.push_str(&format!("    Status: {}\n", row.status()));
        for error in &row.errors {
            out.push_str(&format!("    Error: {error}\n"));
        }
    }
    out.push('\n');
    out
}

fn render_json(rows: &[PluginRow]) -> String {
    let mut array = Vec::with_capacity(rows.len());
    for row in rows {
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
        if let Some(installed_at) = &row.installed_at {
            object.insert(
                "installedAt".to_string(),
                Value::String(installed_at.clone()),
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
        array.push(Value::Object(object));
    }
    serde_json::to_string_pretty(&Value::Array(array)).unwrap_or_else(|_| "[]".to_string())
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
        assert_eq!(
            render_text(&rows),
            "No plugins installed. Use `cometix plugin install` to install a plugin.\n"
        );
        assert_eq!(render_json(&rows), "[]");
    }

    #[test]
    fn disabled_and_failed_rows_render_official_text() {
        let data = installed(serde_json::json!({
            "alpha@mkt": [{ "scope": "project", "installPath": "C:/cache/alpha", "installedAt": "2026-02-02T00:00:00.000Z" }],
            "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        // demo enabled via settings; alpha not enabled.
        let enabled = serde_json::json!({ "demo@market": true, "alpha@mkt": false });
        let known = HashSet::new(); // no marketplaces known → enabled demo fails to load

        let rows = build_rows(&data, &enabled, &known);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "alpha@mkt");
        assert_eq!(rows[0].version, "unknown");
        assert_eq!(rows[0].status(), "× disabled");
        assert_eq!(rows[1].id, "demo@market");
        assert_eq!(rows[1].status(), "× failed to load");
        assert_eq!(rows[1].errors, vec!["Marketplace market not found".to_string()]);

        let text = render_text(&rows);
        let expected = "Installed plugins:\n\n  > alpha@mkt\n    Version: unknown\n    Scope: project\n    Status: × disabled\n\n  > demo@market\n    Version: 1.0.0\n    Scope: user\n    Status: × failed to load\n    Error: Marketplace market not found\n\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn json_keeps_official_field_order_and_errors() {
        let data = installed(serde_json::json!({
            "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        let enabled = serde_json::json!({ "demo@market": true });
        let rows = build_rows(&data, &enabled, &HashSet::new());
        let json = render_json(&rows);
        // Field order preserved by serde_json `preserve_order`.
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
            "demo@market": [{ "scope": "user", "installPath": "C:/cache/demo", "version": "1.0.0", "installedAt": "2026-01-01T00:00:00.000Z" }]
        }));
        let enabled = serde_json::json!({ "demo@market": true });
        let known: HashSet<String> = ["market".to_string()].into_iter().collect();
        let rows = build_rows(&data, &enabled, &known);
        assert_eq!(rows[0].status(), "✓ enabled");
        assert!(rows[0].errors.is_empty());
    }
}
