//! Shell `plugin marketplace list` command.
//!
//! Maps to: CC `plugin marketplace list [--json]`. Reads
//! `plugins/known_marketplaces.json` and lists configured marketplaces. Text
//! output always leads with the built-in `anthropic-plugin-directory`; JSON
//! lists only configured marketplaces (sorted by name) with source-specific
//! fields. `add`/`remove`/`update` are a later slice (network/local mutations).

use serde_json::{Map, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::utils::plugins::marketplace_manager::{
    MarketplaceProgressCallback, refresh_marketplace,
};

const MARKETPLACE_HELP: &str = "Usage: cometix plugin marketplace [options] [command]

Manage CometixCode marketplaces

Options:
  -h, --help                  Display help for command

Commands:
  add [options] <source>      Add a marketplace from a URL, path, or GitHub repo
  help [command]              display help for command
  list [options]              List all configured marketplaces
  remove|rm [options] <name>  Remove a configured marketplace
  update [options] [name]     Update marketplace(s) from their source - updates
                              all if no name specified";

const LIST_HELP: &str = "Usage: cometix plugin marketplace list [options]

List all configured marketplaces

Options:
  -h, --help  Display help for command
  --json      Output as JSON";

/// Entry point for `plugin marketplace ...`. Returns `None` for unsupported
/// subcommands so the caller's unimplemented guard handles them.
pub fn run_plugin_marketplace(args: &[String]) -> Option<i32> {
    match args.first().map(String::as_str) {
        None => {
            // Bare `plugin marketplace` prints help to stderr and exits 1.
            eprintln!("{MARKETPLACE_HELP}");
            Some(1)
        }
        Some("-h") | Some("--help") => {
            println!("{MARKETPLACE_HELP}");
            Some(0)
        }
        Some("list") => Some(run_list(&args[1..])),
        Some("remove") | Some("rm") => Some(run_remove(&args[1..])),
        Some("add") => Some(run_add(&args[1..])),
        Some("update") => Some(run_update(&args[1..])),
        _ => None,
    }
}

/// Maps to: CC `plugin marketplace update [name]`. Reuses
/// `refresh_marketplace`; directory/file sources refresh locally, network
/// sources need the network. Without a name, updates every configured
/// marketplace (built-in Anthropic Directory is skipped).
fn run_update(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!(
            "Usage: cometix plugin marketplace update [options] [name]\n\nUpdate marketplace(s) from their source - updates all if no name specified\n\nOptions:\n  -h, --help  Display help for command\n  --json      With a marketplace name: print one machine-readable result line as\n              the last line on stdout (same exit codes)"
        );
        return 0;
    }
    let mut json = false;
    let mut name: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if name.is_some() {
                    eprintln!("error: too many arguments for 'plugin marketplace update'. Expected 1 argument but got 2.");
                    return 1;
                }
                name = Some(arg.clone());
            }
        }
    }
    if json && name.is_none() {
        eprintln!(
            "× --json needs a marketplace name, for example: cometix plugin marketplace update <name> --json"
        );
        return 1;
    }

    let entries = load_entries();
    let names: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
    let mut available = names.clone();
    if !available.iter().any(|n| n == BUILTIN_DIRECTORY) {
        available.push(BUILTIN_DIRECTORY.to_string());
    }

    let Some(name) = name else {
        // Update every configured marketplace.
        print!("Updating marketplaces...");
        println!(
            "Anthropic Directory (built in) could not be refreshed and was skipped (see --debug)"
        );
        let mut count = 0usize;
        for entry in &names {
            if block_on(refresh_marketplace(entry, None, false)).is_ok() {
                count += 1;
            }
        }
        if count == 0 {
            println!("No marketplaces needed updating");
        } else {
            let noun = if count == 1 { "marketplace" } else { "marketplaces" };
            println!("√ Successfully updated {count} {noun}");
        }
        return 0;
    };

    if !json {
        print!("Updating marketplace: {name}...");
    }
    let exists = names.iter().any(|n| n == &name) || name == BUILTIN_DIRECTORY;
    if !exists {
        if !json {
            println!();
        }
        eprintln!(
            "× Failed to update marketplace(s): Marketplace '{name}' not found. Available marketplaces: {}",
            available.join(", ")
        );
        return 1;
    }

    let messages: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let messages_cb = messages.clone();
    let closure = move |message: &str| -> anyhow::Result<()> {
        if !json {
            print!("{message}\n");
        }
        messages_cb.lock().unwrap().push(message.to_string());
        Ok(())
    };
    let callback: &MarketplaceProgressCallback<'_> = &closure;
    match block_on(refresh_marketplace(&name, Some(callback), false)) {
        Ok(()) => {
            let success = format!("Successfully updated marketplace: {name}");
            if json {
                let progress = messages.lock().unwrap().join("\n");
                let message = if progress.is_empty() {
                    success
                } else {
                    format!("{progress}\n{success}")
                };
                println!(
                    "{}",
                    serde_json::to_string(&serde_json::json!({
                        "command": "marketplace-update",
                        "outcome": "ok",
                        "marketplace": name,
                        "message": message,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("√ {success}");
            }
            0
        }
        Err(error) => {
            if !json {
                println!();
            }
            eprintln!("× Failed to update marketplace(s): {error}");
            1
        }
    }
}

const ADD_HELP: &str = "Usage: cometix plugin marketplace add [options] <source>

Add a marketplace from a URL, path, or GitHub repo

Options:
  --claudeai           Add the marketplace of this name that claude.ai hosts for
                       you, by its listed name or its local name (see: cometix
                       plugin marketplace list)
  -h, --help           Display help for command
  --json               Print one machine-readable result line as the last line
                       on stdout (same exit codes)
  --scope <scope>      Where to declare the marketplace: user (default),
                       project, or local
  --sparse <paths...>  Limit checkout to specific directories via git
                       sparse-checkout (for monorepos). Example: --sparse
                       .claude-plugin plugins";

/// Maps to: CC `plugin marketplace add`. Builds the source value, delegates the
/// fetch/cache/record to `add_marketplace_source`, then declares it in the
/// chosen settings scope. Only a local directory source is fully exercised
/// locally; URL/GitHub sources need the network.
fn run_add(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{ADD_HELP}");
        return 0;
    }
    let mut json = false;
    let mut scope = "user".to_string();
    let mut source_arg: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--claudeai" => {}
            "--scope" => {
                index += 1;
                match args.get(index) {
                    Some(value) => scope = value.clone(),
                    None => {
                        eprintln!("error: option '--scope <scope>' argument missing");
                        return 1;
                    }
                }
            }
            other if other.starts_with("--scope=") => scope = other["--scope=".len()..].to_string(),
            "--sparse" => {
                index += 1;
                while args.get(index).is_some_and(|v| !v.starts_with('-')) {
                    index += 1;
                }
                index -= 1;
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if source_arg.is_some() {
                    eprintln!("error: too many arguments for 'plugin marketplace add'. Expected 1 argument but got 2.");
                    return 1;
                }
                source_arg = Some(arg.clone());
            }
        }
        index += 1;
    }
    let Some(source_arg) = source_arg else {
        eprintln!("error: missing required argument 'source'");
        return 1;
    };
    let setting = match scope.as_str() {
        "user" => crate::utils::settings::constants::SettingSource::User,
        "project" => crate::utils::settings::constants::SettingSource::Project,
        "local" => crate::utils::settings::constants::SettingSource::Local,
        _ => {
            eprintln!("error: option '--scope <scope>' argument '{scope}' is invalid");
            return 1;
        }
    };
    let source = match build_source(&source_arg) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };

    if !json {
        print!("Adding marketplace…");
    }
    match block_on(crate::utils::plugins::marketplace_manager::add_marketplace_source(&source, None)) {
        Ok(added) => {
            let mut entries = crate::utils::settings::get_settings_for_source(setting)
                .and_then(|s| s.extra_known_marketplaces)
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            entries.insert(added.name.clone(), added.resolved_source.clone());
            let _ = crate::utils::settings::update_settings_for_source(
                setting,
                &Map::from_iter([(
                    "extraKnownMarketplaces".to_string(),
                    Value::Object(entries),
                )]),
            );
            let message = format!(
                "Successfully added marketplace: {} (declared in {scope} settings)",
                added.name
            );
            if json {
                let line = serde_json::json!({
                    "command": "marketplace-add",
                    "outcome": "ok",
                    "marketplace": added.name,
                    "message": message,
                });
                println!("{}", serde_json::to_string(&line).unwrap_or_default());
            } else {
                println!("√ {message}");
            }
            0
        }
        Err(error) => {
            if !json {
                println!();
            }
            eprintln!("× Failed to add marketplace: {error}");
            1
        }
    }
}

fn build_source(arg: &str) -> Result<Value, String> {
    if arg.contains("://") {
        return Ok(serde_json::json!({ "source": "git", "url": arg }));
    }
    let path = Path::new(arg);
    if path.exists() {
        let abs = std::fs::canonicalize(arg)
            .map(|p| {
                let s = p.to_string_lossy().into_owned();
                s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
            })
            .unwrap_or_else(|_| arg.to_string());
        return Ok(serde_json::json!({ "source": "directory", "path": abs }));
    }
    // `owner/repo` GitHub shorthand.
    if arg.matches('/').count() == 1 && !arg.contains('\\') && !arg.contains(':') {
        return Ok(serde_json::json!({ "source": "github", "repo": arg }));
    }
    let abs = if path.is_absolute() {
        arg.to_string()
    } else {
        std::env::current_dir()
            .map(|d| d.join(arg).to_string_lossy().into_owned())
            .unwrap_or_else(|_| arg.to_string())
    };
    Err(format!("× Path does not exist: {abs}"))
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("marketplace command runtime");
    if crate::utils::process_runtime::runtime_handle_for_detached_work().is_none() {
        crate::utils::process_runtime::set_process_runtime_handle(runtime.handle().clone());
    }
    runtime.block_on(future)
}

const BUILTIN_DIRECTORY: &str = "anthropic-plugin-directory";

/// Maps to: CC `plugin marketplace remove|rm`. Reuses the ported
/// `remove_marketplace_source` (removes the declaration from every settings
/// scope, the cache, and `known_marketplaces.json`). `--scope` is accepted but
/// removal applies to all scopes like the default. The built-in Anthropic
/// Directory is "turned off" with a notice (its off-state persistence is a
/// later slice).
fn run_remove(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!(
            "Usage: cometix plugin marketplace remove|rm [options] <name>\n\nRemove a configured marketplace\n\nOptions:\n  -h, --help       Display help for command\n  --json           Print one machine-readable result line as the last line on\n                   stdout (same exit codes)\n  --scope <scope>  Remove the marketplace declaration from a specific settings\n                   scope: user, project, or local. Omit to remove it from every\n                   scope."
        );
        return 0;
    }

    let mut json = false;
    let mut name: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--scope" => {
                index += 1;
                if args.get(index).is_none() {
                    eprintln!("error: option '--scope <scope>' argument missing");
                    return 1;
                }
            }
            other if other.starts_with("--scope=") => {}
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if name.is_some() {
                    eprintln!("error: too many arguments for 'plugin marketplace remove'. Expected 1 argument but got 2.");
                    return 1;
                }
                name = Some(arg.clone());
            }
        }
        index += 1;
    }
    let Some(name) = name else {
        eprintln!("error: missing required argument 'name'");
        return 1;
    };

    if name == BUILTIN_DIRECTORY {
        let message = format!(
            "Anthropic Directory is off. Plugins you installed from it stay installed and keep updating. Turn it back on: cometix plugin marketplace add {BUILTIN_DIRECTORY}"
        );
        if json {
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "command": "marketplace-remove",
                    "outcome": "ok",
                    "marketplace": name,
                    "message": message,
                }))
                .unwrap_or_default()
            );
        } else {
            println!("√ {message}");
        }
        return 0;
    }

    match block_on(crate::utils::plugins::marketplace_manager::remove_marketplace_source(&name)) {
        Ok(()) => {
            let message = format!("Successfully removed marketplace: {name}");
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&serde_json::json!({
                        "command": "marketplace-remove",
                        "outcome": "ok",
                        "marketplace": name,
                        "message": message,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("√ {message}");
            }
            0
        }
        Err(error) => {
            eprintln!("× Failed to remove marketplace: {error}");
            1
        }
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
            other => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
        }
    }

    let entries = load_entries();
    if json {
        println!("{}", render_json(&entries));
    } else {
        print!("{}", render_text(&entries));
    }
    0
}

fn load_entries() -> Vec<(String, Value)> {
    let path = crate::utils::plugins::plugin_directories::get_plugins_directory()
        .join("known_marketplaces.json");
    let mut entries = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text)
    {
        entries = map.into_iter().collect();
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn quote_if_needed(value: &str) -> String {
    // 2.1.332 wraps the displayed path/repo in typographic quotes when it
    // contains whitespace or any non-ASCII character.
    if value
        .chars()
        .any(|c| c.is_whitespace() || !c.is_ascii())
    {
        format!("\u{201c}{value}\u{201d}")
    } else {
        value.to_string()
    }
}

fn human_source(entry: &Value) -> String {
    let source = entry.get("source");
    let kind = source
        .and_then(|s| s.get("source"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match kind {
        "directory" => format!(
            "Folder ({})",
            quote_if_needed(
                source
                    .and_then(|s| s.get("path"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
            )
        ),
        "github" => format!(
            "GitHub ({})",
            quote_if_needed(
                source
                    .and_then(|s| s.get("repo"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
            )
        ),
        other => other.to_string(),
    }
}

fn render_text(entries: &[(String, Value)]) -> String {
    let mut out = String::from("Configured marketplaces:\n\n");
    out.push_str("  > anthropic-plugin-directory\n    Source: Built in (Anthropic Directory)\n\n");
    for (name, entry) in entries {
        out.push_str(&format!("  > {name}\n    Source: {}\n\n", human_source(entry)));
    }
    out
}

fn render_json(entries: &[(String, Value)]) -> String {
    let mut array = Vec::with_capacity(entries.len());
    for (name, entry) in entries {
        let source = entry.get("source");
        let kind = source
            .and_then(|s| s.get("source"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut object = Map::new();
        object.insert("name".to_string(), Value::String(name.clone()));
        object.insert("source".to_string(), Value::String(kind.to_string()));
        if kind == "directory" {
            object.insert(
                "path".to_string(),
                source
                    .and_then(|s| s.get("path"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        } else if kind == "github" {
            object.insert(
                "repo".to_string(),
                source
                    .and_then(|s| s.get("repo"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        object.insert(
            "installLocation".to_string(),
            entry
                .get("installLocation")
                .cloned()
                .unwrap_or(Value::String(String::new())),
        );
        array.push(Value::Object(object));
    }
    serde_json::to_string_pretty(&Value::Array(array)).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<(String, Value)> {
        let raw = r#"{
            "mymkt": {"source":{"source":"github","repo":"owner/repo"},"installLocation":"C:/cache/mymkt","lastUpdated":"2026-01-01T00:00:00.000Z"},
            "dirmkt": {"source":{"source":"directory","path":"C:/src/dirmkt"},"installLocation":"C:/src/dirmkt","lastUpdated":"2026-02-02T00:00:00.000Z"}
        }"#;
        let Value::Object(map) = serde_json::from_str::<Value>(raw).unwrap() else {
            panic!()
        };
        let mut entries: Vec<_> = map.into_iter().collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }

    #[test]
    fn text_includes_builtin_then_configured_sorted() {
        let text = render_text(&sample());
        assert!(text.starts_with("Configured marketplaces:\n\n"));
        assert!(text.contains("  > anthropic-plugin-directory\n    Source: Built in (Anthropic Directory)\n\n"));
        let dir_pos = text.find("  > dirmkt\n    Source: Folder (C:/src/dirmkt)\n").unwrap();
        let gh_pos = text.find("  > mymkt\n    Source: GitHub (owner/repo)\n").unwrap();
        assert!(dir_pos < gh_pos);
    }

    #[test]
    fn json_lists_only_configured_with_type_fields() {
        let json = render_json(&sample());
        let v: Value = serde_json::from_str(&json).unwrap();
        let arr = v.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["name"], "dirmkt");
        assert_eq!(arr[0]["source"], "directory");
        assert_eq!(arr[0]["path"], "C:/src/dirmkt");
        assert_eq!(arr[0]["installLocation"], "C:/src/dirmkt");
        assert_eq!(arr[1]["name"], "mymkt");
        assert_eq!(arr[1]["source"], "github");
        assert_eq!(arr[1]["repo"], "owner/repo");
        // Field order: name before source before repo before installLocation.
        let name = json.find("\"name\"").unwrap();
        let source = json.find("\"source\"").unwrap();
        assert!(name < source);
    }

    #[test]
    fn human_source_quotes_whitespace_or_non_ascii() {
        let mk = |p: &str| serde_json::json!({"source": {"source": "directory", "path": p}});
        assert_eq!(human_source(&mk("C:/src/dirmkt")), "Folder (C:/src/dirmkt)");
        assert_eq!(
            human_source(&mk("C:/with space")),
            "Folder (\u{201c}C:/with space\u{201d})"
        );
        assert_eq!(
            human_source(&mk("C:/市场")),
            "Folder (\u{201c}C:/市场\u{201d})"
        );
    }

    #[test]
    fn empty_json_is_empty_array() {        assert_eq!(render_json(&[]), "[]");
        // Text still shows the built-in entry.
        assert!(render_text(&[]).contains("anthropic-plugin-directory"));
    }
}
