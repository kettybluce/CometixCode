//! Shell `plugin configure` command.
//!
//! Maps to: CC `plugin configure <plugin>`. Lists a plugin's `userConfig`
//! options (human + `--json`), and with `--values-stdin` saves values given as
//! a JSON object of strings. Values live in `settings.pluginConfigs`, matching
//! the official storage path (`plugin_options_storage`).

use serde_json::{Map, Value};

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
    let schema: Map<String, Value> = manifest
        .get("userConfig")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if schema.is_empty() {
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
        return 0;
    }

    let schema_value = Value::Object(schema.clone());

    if values_stdin {
        let mut text = String::new();
        if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
            eprintln!("× Failed to read values from stdin");
            return 1;
        }
        let parsed: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("× Failed to parse JSON from stdin: {error}");
                return 1;
            }
        };
        let Value::Object(given) = parsed else {
            eprintln!("× Values from stdin must be a JSON object of strings");
            return 1;
        };
        let mut merged = crate::utils::plugins::plugin_options_storage::load_plugin_options(&id);
        for (key, value) in given {
            if !schema.contains_key(&key) {
                eprintln!("× Unknown option \"{key}\"");
                return 1;
            }
            let text = match &value {
                Value::String(text) => text.clone(),
                Value::Bool(flag) => flag.to_string(),
                Value::Number(number) => number.to_string(),
                _ => {
                    eprintln!("× Invalid value for \"{key}\": expected a string");
                    return 1;
                }
            };
            merged.insert(key, Value::String(text));
        }
        return match crate::utils::plugins::plugin_options_storage::save_plugin_options(
            &id,
            &merged,
            &schema_value,
        ) {
            Ok(()) => {
                println!("Configuration saved. Restart CometixCode to apply it.");
                0
            }
            Err(error) => {
                eprintln!("× {error}");
                1
            }
        };
    }

    let saved = crate::utils::plugins::plugin_options_storage::load_plugin_options(&id);
    let mut inputs = Map::new();
    let mut choices = Map::new();
    let mut configured = Vec::new();
    let mut unconfigured = Vec::new();
    for (key, field) in &schema {
        let field_type = field.get("type").and_then(Value::as_str).unwrap_or("string");
        let is_set = saved.get(key).is_some();
        let input = match saved.get(key) {
            Some(value) => value_to_input_string(value),
            None => default_input_string(field, field_type),
        };
        inputs.insert(key.clone(), Value::String(input));
        if field_type == "boolean" {
            choices.insert(key.clone(), serde_json::json!(["true", "false"]));
        }
        if is_set {
            configured.push(Value::String(key.clone()));
        } else {
            unconfigured.push(Value::String(key.clone()));
        }
    }

    if json {
        let mut object = Map::new();
        object.insert("pluginId".to_string(), Value::String(id.clone()));
        object.insert("displayName".to_string(), Value::String(display_name.clone()));
        object.insert("schema".to_string(), schema_value);
        object.insert("inputs".to_string(), Value::Object(inputs));
        object.insert("choices".to_string(), Value::Object(choices));
        object.insert("configured".to_string(), Value::Array(configured));
        object.insert("unconfigured".to_string(), Value::Array(unconfigured));
        println!("{}", serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_default());
    } else {
        println!("Options for {display_name} ({id}):");
        for (key, field) in &schema {
            let title = field.get("title").and_then(Value::as_str).unwrap_or(key);
            let state = if saved.get(key).is_some() {
                "set"
            } else {
                "not set"
            };
            println!("  > {key} \u{2014} {title} (optional, {state})");
        }
        println!();
        println!(
            "Set values with /plugin configure <plugin> in CometixCode, or pipe a JSON object to `cometix plugin configure <plugin> --values-stdin`."
        );
    }
    0
}

/// The string form of a stored option value (options are stored as strings).
fn value_to_input_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

/// The input shown for an option that has no stored value: booleans fall back to
/// their default as `"true"`/`"false"`; other types default to `""`.
fn default_input_string(field: &Value, field_type: &str) -> String {
    match field_type {
        "boolean" => field
            .get("default")
            .and_then(Value::as_bool)
            .map(|flag| flag.to_string())
            .unwrap_or_else(|| "false".to_string()),
        "number" => field
            .get("default")
            .and_then(Value::as_f64)
            .map(|number| {
                if number.fract() == 0.0 {
                    format!("{}", number as i64)
                } else {
                    number.to_string()
                }
            })
            .unwrap_or_default(),
        _ => String::new(),
    }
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

    #[test]
    fn default_inputs_follow_option_types() {
        assert_eq!(default_input_string(&json!({"type":"boolean","default":false}), "boolean"), "false");
        assert_eq!(default_input_string(&json!({"type":"boolean","default":true}), "boolean"), "true");
        assert_eq!(default_input_string(&json!({"type":"string","default":"fast"}), "string"), "");
        assert_eq!(default_input_string(&json!({"type":"number","default":3}), "number"), "3");
    }
}
