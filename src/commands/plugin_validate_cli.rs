//! Shell `plugin validate` command.
//!
//! Maps to: CC `plugin validate <path>`. Implements manifest validation (via the
//! ported `PluginManifestSchema`) plus the plugin-directory checks (README,
//! LICENSE, icon) and the resulting verdict. The output for a freshly-created
//! plugin matches the official 2.1.332 CLI byte-for-byte.
//!
//! Boundaries (documented): `--json` report, `--profile directory`, and the
//! dynamic "advice" lines (e.g. README install-line) are not implemented yet.

use serde_json::Value;
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: cometix plugin validate [options] <path>

Validate a plugin or marketplace manifest, or the skills, agents, and commands
in a directory

Options:
  -h, --help        Display help for command
  --json            Output the validation report as JSON (same exit codes)
  --profile <name>  Also exit 1 when the plugin directory would refuse a
                    submission of the plugin on a check this command runs";

const README_MSG: &str = "README missing (README_MISSING). This plugin has no README.md. People who install it and the directory's automated review read the README to learn what it does; the first line of a README in the plugin folder also stands in as the listing summary when plugin.json has no description.";
const README_FIX: &str = "Add a README.md to the plugin folder describing what the plugin does, how to use it, and any setup it needs, in at least 40 words. A README at the repository root also counts for a plugin in a sub-folder.";
const LICENSE_MSG: &str = "License missing (LICENSE_MISSING). This plugin has no LICENSE file and plugin.json has no `license`. The directory requires one of them.";
const LICENSE_FIX: &str = "Add a LICENSE file to the plugin folder, or set `license` (an SPDX id) in plugin.json. A LICENSE at the repository root also counts for a plugin in a sub-folder.";
const ICON_MSG: &str = "No icon (ICON_MISSING). No icon found in the plugin. The validator looked for `icon` in plugin.json and for a file at .claude-plugin/icon.png or .svg, assets/icon.png or .svg, or a similar path.";
const ICON_FIX: &str = "Add a square PNG to the plugin folder at .claude-plugin/icon.png, or set `icon` in plugin.json to the path of a square PNG or JPEG in the plugin: 512 to 2048 px on each side, under 2 MB. SVG and WebP are not accepted. That file may become the listing icon only once: the first time the plugin is saved or submitted in the developer portal. Adding or changing it later does not change the icon.";

pub fn run_plugin_validate(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut json = false;
    let mut path: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--profile" => {
                index += 1; // value ignored (not implemented)
            }
            other if other.starts_with("--profile=") => {}
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{other}'");
                return 1;
            }
            _ => {
                if path.is_some() {
                    eprintln!("error: too many arguments for 'plugin validate'. Expected 1 argument but got 2.");
                    return 1;
                }
                path = Some(arg.clone());
            }
        }
        index += 1;
    }
    let Some(path) = path else {
        eprintln!("error: missing required argument 'path'");
        return 1;
    };
    if json {
        eprintln!("× --json validation report is not supported by this build yet.");
        return 1;
    }

    let (plugin_dir, manifest_path) = resolve_paths(&path);

    println!("Validating plugin manifest: {}", manifest_path.display());
    println!();

    let mut manifest_errors: Vec<(String, String)> = Vec::new();
    let mut manifest_value = Value::Null;
    match std::fs::read_to_string(&manifest_path) {
        Err(_) => manifest_errors.push((
            "file".to_string(),
            format!("File not found: {}", manifest_path.display()),
        )),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Err(_) => manifest_errors.push((
                "file".to_string(),
                format!("Failed to parse {}: not valid JSON", manifest_path.display()),
            )),
            Ok(value) => {
                manifest_value = value.clone();
                if let Err(error) =
                    crate::utils::zod::safe_parse(crate::utils::plugins::schemas::plugin_manifest_schema(), &value)
                {
                    for issue in &error.issues {
                        let json = issue.to_json();
                        let path = json["path"]
                            .as_array()
                            .map(|segments| {
                                segments
                                    .iter()
                                    .map(|segment| segment.as_str().unwrap_or("").to_string())
                                    .collect::<Vec<_>>()
                                    .join(".")
                            })
                            .unwrap_or_default();
                        let message = json["message"].as_str().unwrap_or("").to_string();
                        manifest_errors.push((path, message));
                    }
                }
            }
        },
    }

    if !manifest_errors.is_empty() {
        let count = manifest_errors.len();
        let noun = if count == 1 { "error" } else { "errors" };
        println!("× Found {count} {noun}:");
        println!();
        for (path, message) in &manifest_errors {
            println!("  > {path}: {message}");
        }
        println!();
    }

    let has_readme = plugin_dir.join("README.md").is_file();
    let has_license = plugin_dir.join("LICENSE").is_file()
        || plugin_dir.join("LICENSE.md").is_file()
        || plugin_dir.join("LICENCE").is_file()
        || manifest_value
            .get("license")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
    let has_icon = manifest_value
        .get("icon")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
        || icon_file_present(&plugin_dir);

    let mut problems: Vec<(&str, &str, &str)> = Vec::new();
    if !has_readme {
        problems.push(("README.md", README_MSG, README_FIX));
    }
    if !has_license {
        problems.push(("LICENSE", LICENSE_MSG, LICENSE_FIX));
    }
    let warnings: Vec<(&str, &str, &str)> = if has_icon {
        Vec::new()
    } else {
        vec![(".claude-plugin/plugin.json icon", ICON_MSG, ICON_FIX)]
    };

    println!(
        "Plugin directory checks for {}. The plugin directory is the catalog that plugins are submitted to; this is a subset of what it runs.",
        plugin_dir.display()
    );
    println!();
    if !problems.is_empty() {
        let count = problems.len();
        let noun = if count == 1 { "problem" } else { "problems" };
        println!("× Found {count} {noun} the plugin directory refuses a submission for:");
        println!();
        for (label, message, fix) in &problems {
            println!("  > {label}: {message}");
            println!("    Fix: {fix}");
        }
        println!();
    }
    if !warnings.is_empty() {
        let count = warnings.len();
        let noun = if count == 1 { "warning" } else { "warnings" };
        println!("‼ Found {count} plugin directory {noun}:");
        println!();
        for (label, message, fix) in &warnings {
            println!("  > {label}: {message}");
            println!("    Fix: {fix}");
        }
        println!();
    }
    println!(
        "These plugin directory checks do not change the result below. To fail on problems the directory refuses a submission for, run this command with --profile directory."
    );
    println!();
    println!("The directory also runs a safety scan and a policy review that this command does not.");
    println!();

    if manifest_errors.is_empty() {
        println!("√ Validation passed");
        0
    } else {
        println!("× Validation failed");
        1
    }
}

/// Resolve the plugin directory and the manifest path from the CLI argument,
/// which may be either a plugin directory or a `.claude-plugin/plugin.json`.
fn resolve_paths(argument: &str) -> (PathBuf, PathBuf) {
    let raw = PathBuf::from(argument);
    let absolute = std::fs::canonicalize(&raw).unwrap_or_else(|_| {
        if raw.is_absolute() {
            raw.clone()
        } else {
            std::env::current_dir().unwrap_or_default().join(&raw)
        }
    });
    let text = absolute.to_string_lossy().into_owned();
    let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
    let absolute = PathBuf::from(stripped);
    if absolute.file_name().and_then(|name| name.to_str()) == Some("plugin.json") {
        let manifest = absolute.clone();
        let dir = manifest
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| manifest.clone());
        (dir, manifest)
    } else {
        let manifest = absolute.join(".claude-plugin").join("plugin.json");
        (absolute, manifest)
    }
}

fn icon_file_present(dir: &Path) -> bool {
    [
        dir.join(".claude-plugin").join("icon.png"),
        dir.join(".claude-plugin").join("icon.svg"),
        dir.join("assets").join("icon.png"),
        dir.join("assets").join("icon.svg"),
    ]
    .iter()
    .any(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_paths_accepts_dir_and_manifest() {
        let (dir, manifest) = resolve_paths("C:/proj/demo");
        assert!(dir.ends_with("demo"));
        assert!(manifest.ends_with("demo/.claude-plugin/plugin.json"));
        let (dir2, manifest2) = resolve_paths("C:/proj/demo/.claude-plugin/plugin.json");
        assert!(dir2.ends_with("demo"));
        assert!(manifest2.ends_with("demo/.claude-plugin/plugin.json"));
    }
}
