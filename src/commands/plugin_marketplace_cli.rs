//! Shell `plugin marketplace list` command.
//!
//! Maps to: CC `plugin marketplace list [--json]`. Reads
//! `plugins/known_marketplaces.json` and lists configured marketplaces. Text
//! output always leads with the built-in `anthropic-plugin-directory`; JSON
//! lists only configured marketplaces (sorted by name) with source-specific
//! fields. `add`/`remove`/`update` are a later slice (network/local mutations).

use serde_json::{Map, Value};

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
        None | Some("-h") | Some("--help") => {
            println!("{MARKETPLACE_HELP}");
            Some(0)
        }
        Some("list") => Some(run_list(&args[1..])),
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

fn human_source(entry: &Value) -> String {
    let source = entry.get("source");
    let kind = source
        .and_then(|s| s.get("source"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match kind {
        "directory" => format!(
            "Folder ({})",
            source
                .and_then(|s| s.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("")
        ),
        "github" => format!(
            "GitHub ({})",
            source
                .and_then(|s| s.get("repo"))
                .and_then(Value::as_str)
                .unwrap_or("")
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
    fn empty_json_is_empty_array() {
        assert_eq!(render_json(&[]), "[]");
        // Text still shows the built-in entry.
        assert!(render_text(&[]).contains("anthropic-plugin-directory"));
    }
}
