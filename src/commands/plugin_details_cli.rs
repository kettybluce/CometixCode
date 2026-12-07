//! Shell `plugin details` command.
//!
//! Maps to: CC `plugin details <name>`. Prints a plugin's component inventory
//! and projected token cost. The empty-inventory output matches the official
//! contract byte-for-byte; token figures are estimates (official states the
//! same) computed with `rough_token_count_estimation`.

use crate::services::token_estimation::rough_token_count_estimation;
use serde_json::Value;
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: cometix plugin details [options] <name>

Show a plugin's component inventory and projected token cost

Options:
  -h, --help  Display help for command";

struct Component {
    name: String,
    content: String,
}

pub fn run_plugin_details(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut name: Option<String> = None;
    for arg in args {
        if arg.starts_with('-') {
            eprintln!("error: unknown option '{arg}'");
            return 1;
        }
        if name.is_some() {
            eprintln!("error: too many arguments for 'plugin details'. Expected 1 argument but got 2.");
            return 1;
        }
        name = Some(arg.clone());
    }
    let Some(name) = name else {
        eprintln!("error: missing required argument 'name'");
        return 1;
    };

    let installed = crate::utils::plugins::installed_plugins_manager::load_installed_plugins_v2();
    let guard = installed.lock().unwrap();
    let id = resolve_id(&guard, &name);
    let install_path = id.as_ref().and_then(|id| {
        guard
            .get("plugins")
            .and_then(|p| p.get(id))
            .and_then(Value::as_array)
            .and_then(|installs| installs.first())
            .and_then(|entry| entry.get("installPath"))
            .and_then(Value::as_str)
            .map(PathBuf::from)
    });
    let Some((id, install_path)) = id.zip(install_path) else {
        println!(
            "Plugin \"{name}\" not found. Run `cometix plugin list` to see installed plugins, or pass --plugin-dir <path> to load one from disk."
        );
        return 1;
    };
    drop(guard);

    let manifest = std::fs::read_to_string(install_path.join(".claude-plugin").join("plugin.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    let display_name = manifest
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| id.split('@').next().unwrap_or(&id).to_string());
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let description = manifest
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let skills = collect_markdown_components(&install_path.join("skills"));
    let agents = collect_agents(&install_path.join("agents"));
    let hooks = count_hook_commands(&install_path);
    let mcp = count_json_servers(&install_path.join(".mcp.json"), "mcpServers");
    let lsp = count_json_servers(&install_path.join("lsp.json"), "servers");

    println!("{display_name} {version}");
    if !description.is_empty() {
        println!("  Description: {description}");
    }
    println!("  Source: {id}");
    println!();
    println!("Component inventory");
    println!("{}", inventory_line("Skills", &skills));
    println!("{}", inventory_line("Agents", &agents));
    println!("  Hooks ({hooks})");
    println!("  MCP servers ({mcp})");
    println!("  LSP servers ({lsp})");
    println!();
    println!("Projected token cost");

    let all: Vec<&Component> = skills.iter().chain(agents.iter()).collect();
    let always_on: i64 = all
        .iter()
        .map(|c| rough_token_count_estimation(&format!("{}: ", c.name)))
        .sum();
    println!(
        "  Always-on:   ~{} tok   added to every session",
        format_token_count(always_on)
    );

    if !all.is_empty() {
        println!();
        println!("Per-component (rounded)");
        println!("  component  always-on  on-invoke");
        for component in &all {
            let tokens = rough_token_count_estimation(&component.content);
            println!(
                "  {:<11}{:>9}  {:>9}",
                component.name,
                format_rounded(tokens),
                format_rounded(tokens)
            );
        }
        println!();
        println!("  On-invoke cost is paid each time a skill or agent fires.");
        println!("  Token counts are estimates and may differ from actual usage.");
    }
    0
}

fn inventory_line(label: &str, components: &[Component]) -> String {
    if components.is_empty() {
        format!("  {label} (0)")
    } else {
        let names = components
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!("  {label} ({})  {names}", components.len())
    }
}

fn collect_markdown_components(dir: &Path) -> Vec<Component> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let skill = path.join("SKILL.md");
                if let Ok(content) = std::fs::read_to_string(&skill) {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    out.push(Component { name, content });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn collect_agents(dir: &Path) -> Vec<Component> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("md")
                && let Ok(content) = std::fs::read_to_string(&path)
            {
                let name = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push(Component { name, content });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn count_hook_commands(install_path: &Path) -> usize {
    let path = install_path.join("hooks").join("hooks.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    let Ok(Value::Object(events)) = serde_json::from_str::<Value>(&text) else {
        return 0;
    };
    events
        .values()
        .filter_map(Value::as_array)
        .map(|entries| entries.len())
        .sum()
}

fn count_json_servers(path: &Path, key: &str) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get(key).and_then(Value::as_object).map(|m| m.len()))
        .unwrap_or(0)
}

fn format_token_count(tokens: i64) -> String {
    if tokens < 1000 {
        tokens.to_string()
    } else {
        format!("{:.1}k", tokens as f64 / 1000.0)
    }
}

fn format_rounded(tokens: i64) -> String {
    if tokens < 20 {
        "< 20".to_string()
    } else {
        format!("~{}", (tokens / 10) * 10)
    }
}

fn resolve_id(guard: &Value, name: &str) -> Option<String> {
    let plugins = guard.get("plugins")?.as_object()?;
    if name.contains('@') {
        return plugins.contains_key(name).then(|| name.to_string());
    }
    let prefix = format!("{name}@");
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

    #[test]
    fn token_count_formatting() {
        assert_eq!(format_token_count(0), "0");
        assert_eq!(format_token_count(8), "8");
        assert_eq!(format_token_count(1500), "1.5k");
        assert_eq!(format_rounded(0), "< 20");
        assert_eq!(format_rounded(19), "< 20");
        assert_eq!(format_rounded(120), "~120");
    }

    #[test]
    fn inventory_line_shape() {
        let empty: Vec<Component> = Vec::new();
        assert_eq!(inventory_line("Skills", &empty), "  Skills (0)");
        let one = vec![Component { name: "one".into(), content: String::new() }];
        assert_eq!(inventory_line("Skills", &one), "  Skills (1)  one");
    }
}
