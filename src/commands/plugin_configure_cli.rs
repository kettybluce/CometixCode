//! Shell `plugin configure` command.
//!
//! Maps to: CC `plugin configure <plugin>`. Verified for the common case where
//! a plugin declares no `userConfig` options (human + `--json`). Listing and
//! saving values for a plugin that *does* declare options, and `--values-stdin`,
//! are a later slice (documented boundary).

use serde_json::Value;

const HELP: &str = "Usage: cometix plugin configure [options] <plugin>

Show a plugin's options and which are unset, or save values from stdin with
--values-stdin

Options:
  -h, --help      Display help for command
  --json          Output as JSON
  --values-stdin  Read option values from stdin as a JSON object of single-line
                  strings; options left out keep their values";

pub fn run_plugin_configure(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut json = false;
    let mut values_stdin = false;
    let mut plugin: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--values-stdin" => values_stdin = true,
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if plugin.is_some() {
                    eprintln!("error: too many arguments for 'plugin configure'. Expected 1 argument but got 2.");
                    return 1;
                }
                plugin = Some(arg.clone());
            }
        }
    }
    let Some(plugin) = plugin else {
        eprintln!("error: missing required argument 'plugin'");
        return 1;
    };

    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let guard = installed.lock().unwrap();
    let id = resolve_id(&guard, &plugin);
    let install_path = id.as_ref().and_then(|id| {
        guard
            .get("plugins")
            .and_then(|p| p.get(id))
            .and_then(Value::as_array)
            .and_then(|installs| installs.first())
            .and_then(|entry| entry.get("installPath"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    let Some((id, install_path)) = id.zip(install_path) else {
        eprintln!(
            "No installed plugin has the id \"{plugin}\". Use its full id (name@marketplace), as `cometix plugin list` shows it."
        );
        return 1;
    };
    drop(guard);

    let manifest = std::fs::read_to_string(
        std::path::Path::new(&install_path)
            .join(".claude-plugin")
            .join("plugin.json"),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    .unwrap_or(Value::Null);
    let display_name = manifest
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| id.split('@').next().unwrap_or(&id).to_string());
    let has_options = manifest
        .get("userConfig")
        .and_then(Value::as_object)
        .is_some_and(|options| !options.is_empty());

    if has_options || values_stdin {
        eprintln!(
            "× Configuring a plugin's declared options (listing or saving values) is not supported in this build yet."
        );
        return 1;
    }

    if json {
        let line = serde_json::json!({
            "pluginId": id,
            "displayName": display_name,
            "schema": {},
            "inputs": {},
            "choices": {},
            "configured": [],
            "unconfigured": [],
        });
        println!("{}", serde_json::to_string_pretty(&line).unwrap_or_default());
    } else {
        println!("{display_name} ({id}) has no options to set.");
    }
    0
}

fn resolve_id(guard: &Value, plugin: &str) -> Option<String> {
    let plugins = guard.get("plugins")?.as_object()?;
    if plugin.contains('@') {
        return plugins.contains_key(plugin).then(|| plugin.to_string());
    }
    let prefix = format!("{plugin}@");
    let matches: Vec<&String> = plugins.keys().filter(|key| key.starts_with(&prefix)).collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolve_id_prefers_exact_and_unique_bare_name() {
        let guard = json!({"plugins": {"foo@m": [], "bar@m": [], "baz@m2": []}});
        assert_eq!(resolve_id(&guard, "foo@m"), Some("foo@m".to_string()));
        assert_eq!(resolve_id(&guard, "bar"), Some("bar@m".to_string()));
        assert_eq!(resolve_id(&guard, "baz"), Some("baz@m2".to_string()));
        assert_eq!(resolve_id(&guard, "nope"), None);
    }
}
