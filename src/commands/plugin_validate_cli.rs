//! Shell `plugin validate` command.
//!
//! Maps to: CC `plugin validate <path>`. Manifest diagnostics come from the
//! ported `utils::plugins::validate_plugin::validate_plugin_manifest` engine;
//! the "plugin directory checks" section (README/LICENSE/icon) and the verdict
//! are rendered here. Human and `--json` output for a freshly-created plugin
//! match the official 2.1.332 CLI byte-for-byte, and `--profile directory`
//! makes blocking directory problems fatal (as official).
//!
//! Boundaries (documented): plugins with components (skills/agents/…, non-empty
//! `contents`/`provides`), the README word-count/install-line advice and image
//! validity checks, and other directory checks are not implemented yet.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: cometix plugin validate [options] <path>

Validate a plugin or marketplace manifest, or the skills, agents, and commands
in a directory

Options:
  -h, --help        Display help for command
  --json            Output the validation report as JSON (same exit codes)
  --profile <name>  Also exit 1 when the plugin directory would refuse a
                    submission of the plugin on a check this command runs";

const DIRECTORY_FAILURE: &str =
    "--profile directory: the plugin directory would refuse a submission of this plugin";

struct Finding {
    code: &'static str,
    title: &'static str,
    severity: &'static str,
    blocking: bool,
    file: &'static str,
    field: &'static str,
    message: &'static str,
    fix: &'static str,
}

const README: Finding = Finding {
    code: "README_MISSING",
    title: "README missing",
    severity: "error",
    blocking: true,
    file: "README.md",
    field: "",
    message: "This plugin has no README.md. People who install it and the directory's automated review read the README to learn what it does; the first line of a README in the plugin folder also stands in as the listing summary when plugin.json has no description.",
    fix: "Add a README.md to the plugin folder describing what the plugin does, how to use it, and any setup it needs, in at least 40 words. A README at the repository root also counts for a plugin in a sub-folder.",
};
const LICENSE: Finding = Finding {
    code: "LICENSE_MISSING",
    title: "License missing",
    severity: "error",
    blocking: true,
    file: "LICENSE",
    field: "",
    message: "This plugin has no LICENSE file and plugin.json has no `license`. The directory requires one of them.",
    fix: "Add a LICENSE file to the plugin folder, or set `license` (an SPDX id) in plugin.json. A LICENSE at the repository root also counts for a plugin in a sub-folder.",
};
const ICON: Finding = Finding {
    code: "ICON_MISSING",
    title: "No icon",
    severity: "warning",
    blocking: false,
    file: ".claude-plugin/plugin.json",
    field: "icon",
    message: "No icon found in the plugin. The validator looked for `icon` in plugin.json and for a file at .claude-plugin/icon.png or .svg, assets/icon.png or .svg, or a similar path.",
    fix: "Add a square PNG to the plugin folder at .claude-plugin/icon.png, or set `icon` in plugin.json to the path of a square PNG or JPEG in the plugin: 512 to 2048 px on each side, under 2 MB. SVG and WebP are not accepted. That file may become the listing icon only once: the first time the plugin is saved or submitted in the developer portal. Adding or changing it later does not change the icon.",
};

pub fn run_plugin_validate(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let mut json = false;
    let mut profile: Option<String> = None;
    let mut path: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--profile" => {
                index += 1;
                profile = args.get(index).cloned();
            }
            other if other.starts_with("--profile=") => {
                profile = Some(other["--profile=".len()..].to_string());
            }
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
    let directory_profile = profile.as_deref() == Some("directory");

    let (plugin_dir, manifest_path) = resolve_paths(&path);
    let manifest_display = manifest_path.display().to_string();

    let manifest_str = manifest_path.to_string_lossy().into_owned();
    let mut errors: Vec<(String, String, Value)> = Vec::new();
    let mut warnings: Vec<(String, String, Value)> = Vec::new();
    let validated = crate::utils::process_runtime::block_on_from_sync(async move {
        crate::utils::plugins::validate_plugin::validate_plugin_manifest(&manifest_str).await
    });
    match validated {
        Some(Ok(result)) => {
            errors = result
                .errors
                .into_iter()
                .map(|e| (e.path, e.message, Value::Null))
                .collect();
            warnings = result
                .warnings
                .into_iter()
                .map(|w| (w.path, w.message, Value::Null))
                .collect();
        }
        Some(Err(error)) => errors.push(("file".to_string(), error.to_string(), Value::Null)),
        None => errors.push((
            "file".to_string(),
            format!("File not found: {manifest_display}"),
            Value::Null,
        )),
    }

    let manifest_value = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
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

    let mut findings: Vec<&Finding> = Vec::new();
    if !has_readme {
        findings.push(&README);
    }
    if !has_license {
        findings.push(&LICENSE);
    }
    if !has_icon {
        findings.push(&ICON);
    }
    let blocking_problem = findings.iter().any(|finding| finding.blocking);
    let manifest_ok = errors.is_empty();
    let directory_failure = if directory_profile && blocking_problem {
        Some(DIRECTORY_FAILURE)
    } else {
        None
    };
    let failed = !manifest_ok || directory_failure.is_some();
    let code = if failed { 1 } else { 0 };

    if json {
        println!(
            "{}",
            render_json(
                &manifest_display,
                &errors,
                &warnings,
                &findings,
                manifest_ok,
                profile.as_deref(),
                directory_failure,
            )
        );
        return code;
    }

    println!("Validating plugin manifest: {manifest_display}");
    println!();
    if !errors.is_empty() {
        let count = errors.len();
        let noun = if count == 1 { "error" } else { "errors" };
        println!("× Found {count} {noun}:");
        println!();
        for (path, message, _) in &errors {
            println!("  > {path}: {message}");
        }
        println!();
    }
    if !warnings.is_empty() {
        let count = warnings.len();
        let noun = if count == 1 { "warning" } else { "warnings" };
        println!("‼ Found {count} {noun}:");
        println!();
        for (path, message, _) in &warnings {
            println!("  > {path}: {message}");
        }
        println!();
    }

    let problems: Vec<&Finding> = findings
        .iter()
        .copied()
        .filter(|finding| finding.severity == "error")
        .collect();
    let directory_warnings: Vec<&Finding> = findings
        .iter()
        .copied()
        .filter(|finding| finding.severity == "warning")
        .collect();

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
        for finding in &problems {
            println!("  > {}: {} ({}). {}", finding.file, finding.title, finding.code, finding.message);
            println!("    Fix: {}", finding.fix);
        }
        println!();
    }
    if !directory_warnings.is_empty() {
        let count = directory_warnings.len();
        let noun = if count == 1 { "warning" } else { "warnings" };
        println!("‼ Found {count} plugin directory {noun}:");
        println!();
        for finding in &directory_warnings {
            println!("  > {} {}: {} ({}). {}", finding.file, finding.field, finding.title, finding.code, finding.message);
            println!("    Fix: {}", finding.fix);
        }
        println!();
    }
    if !directory_profile {
        println!(
            "These plugin directory checks do not change the result below. To fail on problems the directory refuses a submission for, run this command with --profile directory."
        );
        println!();
    }
    println!("The directory also runs a safety scan and a policy review that this command does not.");
    println!();

    if !manifest_ok {
        println!("× Validation failed");
    } else if let Some(failure) = directory_failure {
        println!("× Validation failed ({failure})");
    } else if !warnings.is_empty() {
        println!("√ Validation passed with warnings");
    } else {
        println!("√ Validation passed");
    }
    code
}

fn render_json(
    target: &str,
    errors: &[(String, String, Value)],
    warnings: &[(String, String, Value)],
    findings: &[&Finding],
    manifest_ok: bool,
    profile: Option<&str>,
    directory_failure: Option<&str>,
) -> String {
    let success = manifest_ok && directory_failure.is_none();

    let issue = |list: &[(String, String, Value)]| -> Value {
        Value::Array(
            list.iter()
                .map(|(path, message, code)| {
                    let mut object = Map::new();
                    object.insert("path".to_string(), Value::String(path.clone()));
                    object.insert("message".to_string(), Value::String(message.clone()));
                    object.insert("code".to_string(), code.clone());
                    Value::Object(object)
                })
                .collect(),
        )
    };

    let mut manifest = Map::new();
    manifest.insert("file".to_string(), Value::String(target.to_string()));
    manifest.insert("type".to_string(), Value::String("plugin".to_string()));
    manifest.insert("errors".to_string(), issue(errors));
    manifest.insert("warnings".to_string(), issue(warnings));
    manifest.insert("notes".to_string(), Value::Array(vec![]));
    manifest.insert("gatingHooks".to_string(), Value::Array(vec![]));
    manifest.insert("wasm".to_string(), Value::Array(vec![]));
    manifest.insert("modules".to_string(), Value::Array(vec![]));

    let provides = if manifest_ok {
        json_empty_object(&[
            "modules",
            "hooks",
            "mcpServers",
            "lspServers",
            "monitors",
            "skills",
            "commands",
            "agents",
            "outputStyles",
            "themes",
            "workflows",
            "bin",
        ])
    } else {
        Value::Null
    };
    let hosts = if manifest_ok {
        let mut hosts = Map::new();
        hosts.insert("named".to_string(), Value::Array(vec![]));
        hosts.insert("unread".to_string(), Value::Array(vec![]));
        let mut declared = Map::new();
        declared.insert("plugin".to_string(), Value::Bool(false));
        declared.insert("servers".to_string(), Value::Array(vec![]));
        hosts.insert("declared".to_string(), Value::Object(declared));
        Value::Object(hosts)
    } else {
        Value::Null
    };

    let mut directory = Map::new();
    directory.insert(
        "profile".to_string(),
        profile.map(|p| Value::String(p.to_string())).unwrap_or(Value::Null),
    );
    let finding_values: Vec<Value> = findings
        .iter()
        .map(|finding| {
            let mut object = Map::new();
            object.insert("code".to_string(), Value::String(finding.code.to_string()));
            object.insert("title".to_string(), Value::String(finding.title.to_string()));
            object.insert("severity".to_string(), Value::String(finding.severity.to_string()));
            object.insert("blocking".to_string(), Value::Bool(finding.blocking));
            object.insert("hold".to_string(), Value::Bool(false));
            object.insert("file".to_string(), Value::String(finding.file.to_string()));
            object.insert("field".to_string(), Value::String(finding.field.to_string()));
            object.insert("message".to_string(), Value::String(finding.message.to_string()));
            object.insert("fix".to_string(), Value::String(finding.fix.to_string()));
            Value::Object(object)
        })
        .collect();
    directory.insert("findings".to_string(), Value::Array(finding_values));
    directory.insert("undecided".to_string(), Value::Array(vec![]));
    directory.insert("incomplete".to_string(), Value::Bool(false));
    directory.insert(
        "failure".to_string(),
        directory_failure.map(|f| Value::String(f.to_string())).unwrap_or(Value::Null),
    );
    directory.insert("notes".to_string(), Value::Array(vec![]));

    let mut root = Map::new();
    root.insert("success".to_string(), Value::Bool(success));
    root.insert("strict".to_string(), Value::Bool(false));
    root.insert("target".to_string(), Value::String(target.to_string()));
    root.insert("manifest".to_string(), Value::Object(manifest));
    root.insert("contents".to_string(), Value::Array(vec![]));
    root.insert("provides".to_string(), provides);
    root.insert("hosts".to_string(), hosts);
    root.insert("advice".to_string(), Value::Array(vec![]));
    root.insert("directory".to_string(), Value::Object(directory));
    serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default()
}

fn json_empty_object(keys: &[&str]) -> Value {
    let mut object = Map::new();
    for key in keys {
        object.insert((*key).to_string(), Value::Array(vec![]));
    }
    Value::Object(object)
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
