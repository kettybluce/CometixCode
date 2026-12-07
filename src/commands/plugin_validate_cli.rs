//! Shell `plugin validate` command.
//!
//! Maps to: CC `plugin validate <path>`. Manifest diagnostics come from the
//! ported `utils::plugins::validate_plugin::validate_plugin_manifest` engine;
//! the "plugin directory checks" section (README/LICENSE/icon), the README
//! install-line "advice", and the verdict are rendered here. For a freshly
//! created plugin, the README length/advice cases, and icon validity, the human
//! and `--json` output match the official 2.1.332 CLI byte-for-byte, and
//! `--profile directory` makes blocking directory problems fatal (as official).
//!
//! Boundaries (documented): plugins with components (skills/agents/…, non-empty
//! `contents`/`provides`) and other directory checks are not implemented yet.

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
const MIN_README_WORDS: usize = 40;

struct Finding {
    code: &'static str,
    title: String,
    severity: &'static str,
    blocking: bool,
    file: String,
    field: String,
    message: String,
    fix: Option<String>,
}

struct Advice {
    file: String,
    message: String,
    install_line: String,
}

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
            errors = result.errors.into_iter().map(|e| (e.path, e.message, Value::Null)).collect();
            warnings = result.warnings.into_iter().map(|w| (w.path, w.message, Value::Null)).collect();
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
    let plugin_name = manifest_value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let readme_path = plugin_dir.join("README.md");
    let readme = std::fs::read_to_string(&readme_path).ok();
    let has_license = plugin_dir.join("LICENSE").is_file()
        || plugin_dir.join("LICENSE.md").is_file()
        || plugin_dir.join("LICENCE").is_file()
        || manifest_value
            .get("license")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
    let icon = icon_candidate(&plugin_dir, &manifest_value);

    let mut findings: Vec<Finding> = Vec::new();
    match &readme {
        None => findings.push(readme_missing()),
        Some(text) => {
            let words = text.split_whitespace().count();
            if words < MIN_README_WORDS {
                findings.push(readme_trivial(words));
            }
        }
    }
    if !has_license {
        findings.push(license_missing());
    }
    match &icon {
        None => findings.push(icon_missing()),
        Some((icon_path, relative)) => {
            if !icon_is_usable(icon_path) {
                findings.push(icon_invalid(relative));
            }
        }
    }

    let mut advice: Vec<Advice> = Vec::new();
    if let Some(text) = &readme
        && !plugin_name.is_empty()
        && !readme_has_install_line(text, &plugin_name)
    {
        advice.push(Advice {
            file: readme_path.display().to_string(),
            message: format!(
                "This README has no line that installs \"{plugin_name}\" from a marketplace. Add the install line, which works in one step on Claude Code 2.1.275 or later. Validate the folder that holds its marketplace.json to have <owner>/<repo> filled in, and the name its marketplace lists it under."
            ),
            install_line: format!("/plugin install {plugin_name} --marketplace <owner>/<repo>"),
        });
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

    let (provides_skills, provides_commands, provides_agents) = if manifest_ok {
        detect_provides(&plugin_dir, &plugin_name)
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    if json {
        println!(
            "{}",
            render_json(
                &manifest_display,
                &errors,
                &warnings,
                &findings,
                &advice,
                manifest_ok,
                profile.as_deref(),
                directory_failure,
                &provides_skills,
                &provides_commands,
                &provides_agents,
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

    let problems: Vec<&Finding> = findings.iter().filter(|f| f.severity == "error").collect();
    let directory_warnings: Vec<&Finding> =
        findings.iter().filter(|f| f.severity == "warning").collect();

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
            if let Some(fix) = &finding.fix {
                println!("    Fix: {fix}");
            }
        }
        println!();
    }
    if !directory_warnings.is_empty() {
        let count = directory_warnings.len();
        let noun = if count == 1 { "warning" } else { "warnings" };
        println!("‼ Found {count} plugin directory {noun}:");
        println!();
        for finding in &directory_warnings {
            let qualifier = if finding.field.is_empty() {
                String::new()
            } else {
                format!(" {}", finding.field)
            };
            println!("  > {}{}: {} ({}). {}", finding.file, qualifier, finding.title, finding.code, finding.message);
            if let Some(fix) = &finding.fix {
                println!("    Fix: {fix}");
            }
        }
        println!();
    }
    if !directory_profile {
        if problems.is_empty() {
            println!("These plugin directory checks do not change the result below.");
        } else {
            println!(
                "These plugin directory checks do not change the result below. To fail on problems the directory refuses a submission for, run this command with --profile directory."
            );
        }
        println!();
    }
    println!("The directory also runs a safety scan and a policy review that this command does not.");
    println!();
    if !advice.is_empty() {
        println!("i Advice (does not change the verdict):");
        println!();
        for advice in &advice {
            println!("  > {}: {}", advice.file, advice.message);
            println!("      {}", advice.install_line);
        }
        println!();
    }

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

fn readme_missing() -> Finding {
    Finding {
        code: "README_MISSING",
        title: "README missing".to_string(),
        severity: "error",
        blocking: true,
        file: "README.md".to_string(),
        field: String::new(),
        message: "This plugin has no README.md. People who install it and the directory's automated review read the README to learn what it does; the first line of a README in the plugin folder also stands in as the listing summary when plugin.json has no description.".to_string(),
        fix: Some("Add a README.md to the plugin folder describing what the plugin does, how to use it, and any setup it needs, in at least 40 words. A README at the repository root also counts for a plugin in a sub-folder.".to_string()),
    }
}

fn readme_trivial(words: usize) -> Finding {
    Finding {
        code: "README_TRIVIAL",
        title: "README too short or couldn\u{2019}t be read".to_string(),
        severity: "error",
        blocking: true,
        file: "README.md".to_string(),
        field: String::new(),
        message: format!("README has {words} words; at least 40 are required so the listing has a usable description."),
        fix: Some("Add a few sentences on what the plugin does, how to use it and any setup it needs: at least 40 words in all.".to_string()),
    }
}

fn license_missing() -> Finding {
    Finding {
        code: "LICENSE_MISSING",
        title: "License missing".to_string(),
        severity: "error",
        blocking: true,
        file: "LICENSE".to_string(),
        field: String::new(),
        message: "This plugin has no LICENSE file and plugin.json has no `license`. The directory requires one of them.".to_string(),
        fix: Some("Add a LICENSE file to the plugin folder, or set `license` (an SPDX id) in plugin.json. A LICENSE at the repository root also counts for a plugin in a sub-folder.".to_string()),
    }
}

fn icon_missing() -> Finding {
    Finding {
        code: "ICON_MISSING",
        title: "No icon".to_string(),
        severity: "warning",
        blocking: false,
        file: ".claude-plugin/plugin.json".to_string(),
        field: "icon".to_string(),
        message: "No icon found in the plugin. The validator looked for `icon` in plugin.json and for a file at .claude-plugin/icon.png or .svg, assets/icon.png or .svg, or a similar path.".to_string(),
        fix: Some("Add a square PNG to the plugin folder at .claude-plugin/icon.png, or set `icon` in plugin.json to the path of a square PNG or JPEG in the plugin: 512 to 2048 px on each side, under 2 MB. SVG and WebP are not accepted. That file may become the listing icon only once: the first time the plugin is saved or submitted in the developer portal. Adding or changing it later does not change the icon.".to_string()),
    }
}

fn icon_invalid(file: &str) -> Finding {
    Finding {
        code: "ICON_INVALID",
        title: "Icon can\u{2019}t be used".to_string(),
        severity: "warning",
        blocking: false,
        file: file.to_string(),
        field: String::new(),
        message: "Icon file is not a usable SVG/PNG (unrecognised format, or an SVG with script, event handlers, foreignObject, animation, style or non-fragment references).".to_string(),
        fix: None,
    }
}

/// Whether the README already contains an install line for this plugin.
fn readme_has_install_line(text: &str, name: &str) -> bool {
    text.lines().any(|line| {
        let lower = line.to_lowercase();
        lower.contains("plugin install") && line.contains(name)
    })
}

/// Locate the plugin icon: `icon` in plugin.json, else a well-known path.
/// Returns the absolute path and the plugin-relative path (forward slashes).
fn icon_candidate(dir: &Path, manifest: &Value) -> Option<(PathBuf, String)> {
    if let Some(icon) = manifest.get("icon").and_then(Value::as_str).filter(|v| !v.is_empty()) {
        let path = dir.join(icon);
        if path.is_file() {
            return Some((path, icon.replace('\\', "/")));
        }
    }
    for relative in [
        ".claude-plugin/icon.png",
        ".claude-plugin/icon.svg",
        "assets/icon.png",
        "assets/icon.svg",
        "icon.png",
        "icon.svg",
    ] {
        let path = dir.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
        if path.is_file() {
            return Some((path, relative.to_string()));
        }
    }
    None
}

/// A conservative usability check: only report a file as unusable when it is
/// clearly so (wrong PNG signature/size, an unsafe SVG, or an unsupported
/// format). Formats we do not decode (JPEG) are treated as usable to avoid
/// false positives.
fn icon_is_usable(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase();
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    match extension.as_str() {
        "png" => {
            const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            if !bytes.starts_with(&PNG_SIGNATURE) || bytes.len() < 24 {
                return false;
            }
            let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
            let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
            let square = width == height;
            let in_range = (512..=2048).contains(&width) && (512..=2048).contains(&height);
            let size_ok = bytes.len() < 2 * 1024 * 1024;
            square && in_range && size_ok
        }
        "svg" => {
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            const FORBIDDEN: [&str; 10] = [
                "<script",
                "foreignobject",
                "<animate",
                "<style",
                "javascript:",
                "xlink:href=\"http",
                "href=\"http",
                "onload",
                "onerror",
                "onclick",
            ];
            !FORBIDDEN.iter().any(|needle| text.contains(needle))
        }
        "jpg" | "jpeg" => true,
        _ => false,
    }
}

/// Scan the plugin directory for the skills/commands/agents it provides, using
/// the `<plugin>:<name>` ids the official validator reports.
fn detect_provides(dir: &Path, plugin: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut skills = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir.join("skills")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("SKILL.md").is_file() {
                skills.push(entry.file_name().to_string_lossy().to_string());
            }
        }
    }
    skills.sort();
    let skills: Vec<String> = skills.iter().map(|name| format!("{plugin}:{name}")).collect();
    let commands: Vec<String> = collect_markdown(&dir.join("commands"))
        .into_iter()
        .map(|name| format!("{plugin}:{name}"))
        .collect();
    let agents: Vec<String> = collect_markdown(&dir.join("agents"))
        .into_iter()
        .map(|name| format!("{plugin}:{name}"))
        .collect();
    (skills, commands, agents)
}

/// Recursively collect markdown file ids under `dir` (path without `.md`,
/// directories joined with `:`), sorted.
fn collect_markdown(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}:"), out);
            } else if let Some(stem) = name.strip_suffix(".md") {
                out.push(format!("{prefix}{stem}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    out
}

fn render_json(
    target: &str,
    errors: &[(String, String, Value)],
    warnings: &[(String, String, Value)],
    findings: &[Finding],
    advice: &[Advice],
    manifest_ok: bool,
    profile: Option<&str>,
    directory_failure: Option<&str>,
    provides_skills: &[String],
    provides_commands: &[String],
    provides_agents: &[String],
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
        let mut provides = Map::new();
        for key in ["modules", "hooks", "mcpServers", "lspServers", "monitors"] {
            provides.insert(key.to_string(), Value::Array(vec![]));
        }
        provides.insert(
            "skills".to_string(),
            Value::Array(provides_skills.iter().map(|n| Value::String(n.clone())).collect()),
        );
        provides.insert(
            "commands".to_string(),
            Value::Array(provides_commands.iter().map(|n| Value::String(n.clone())).collect()),
        );
        provides.insert(
            "agents".to_string(),
            Value::Array(provides_agents.iter().map(|n| Value::String(n.clone())).collect()),
        );
        for key in ["outputStyles", "themes", "workflows", "bin"] {
            provides.insert(key.to_string(), Value::Array(vec![]));
        }
        Value::Object(provides)
    } else {
        Value::Null
    };
    let hosts = if manifest_ok {
        let mut hosts = Map::new();
        hosts.insert("named".to_string(), Value::Array(vec![]));
        let mut unread = Vec::new();
        for name in provides_skills {
            let mut entry = Map::new();
            entry.insert("kind".to_string(), Value::String("skills".to_string()));
            entry.insert("name".to_string(), Value::String(name.clone()));
            entry.insert("reason".to_string(), Value::String("process".to_string()));
            unread.push(Value::Object(entry));
        }
        for name in provides_commands {
            let mut entry = Map::new();
            entry.insert("kind".to_string(), Value::String("commands".to_string()));
            entry.insert("name".to_string(), Value::String(name.clone()));
            entry.insert("reason".to_string(), Value::String("process".to_string()));
            unread.push(Value::Object(entry));
        }
        hosts.insert("unread".to_string(), Value::Array(unread));
        let mut declared = Map::new();
        declared.insert("plugin".to_string(), Value::Bool(false));
        declared.insert("servers".to_string(), Value::Array(vec![]));
        hosts.insert("declared".to_string(), Value::Object(declared));
        Value::Object(hosts)
    } else {
        Value::Null
    };

    let advice_values: Vec<Value> = advice
        .iter()
        .map(|item| {
            let mut object = Map::new();
            object.insert("file".to_string(), Value::String(item.file.clone()));
            object.insert("message".to_string(), Value::String(item.message.clone()));
            object.insert("installLine".to_string(), Value::String(item.install_line.clone()));
            Value::Object(object)
        })
        .collect();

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
            object.insert("title".to_string(), Value::String(finding.title.clone()));
            object.insert("severity".to_string(), Value::String(finding.severity.to_string()));
            object.insert("blocking".to_string(), Value::Bool(finding.blocking));
            object.insert("hold".to_string(), Value::Bool(false));
            object.insert("file".to_string(), Value::String(finding.file.clone()));
            object.insert("field".to_string(), Value::String(finding.field.clone()));
            object.insert("message".to_string(), Value::String(finding.message.clone()));
            object.insert(
                "fix".to_string(),
                finding.fix.clone().map(Value::String).unwrap_or(Value::Null),
            );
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
    root.insert("advice".to_string(), Value::Array(advice_values));
    root.insert("directory".to_string(), Value::Object(directory));
    serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default()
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

    #[test]
    fn readme_word_count_and_install_line() {
        let short = "# demo2\n\nThis plugin does useful things for your project. It helps a lot.\n";
        assert_eq!(short.split_whitespace().count(), 14);
        assert!(!readme_has_install_line(short, "demo2"));
        assert!(readme_has_install_line("/plugin install demo2 --marketplace o/r", "demo2"));
    }
}
