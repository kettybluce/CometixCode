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
  --profile <name>  Also exit 1 when the plugin directory (the catalog that
                    plugins are submitted to) would refuse a submission of the
                    plugin on a check this command runs, such as a missing
                    README, or when such a check could not be made: plugin.json
                    lists more than 16 files for MCP servers or for hooks (16 of
                    each are checked), or an MCP or hooks file is one these
                    checks cannot use, such as one that is not valid JSON. With
                    --strict, also fail on its warnings. The directory runs more
                    checks. (choices: \"directory\")
  --strict          Treat warnings as errors (exit 1). Use in CI to fail on
                    unrecognized fields, missing metadata, and other issues that
                    the runtime tolerates.";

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
    let mut strict = false;
    let mut profile: Option<String> = None;
    let mut path: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--json" => json = true,
            "--strict" => strict = true,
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
    // A non-existent target is reported as a missing manifest and the directory
    // checks are skipped (matching the official CLI).
    let manifest_missing = !manifest_path.exists();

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
    let provides = build_provides(&plugin_dir, &manifest_value, &plugin_name);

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

    // A plugin that talks to a remote MCP server must declare a privacy policy.
    let has_remote = !provides.named.is_empty();
    let readme_has_privacy_link = readme
        .as_deref()
        .is_some_and(|text| text.contains("](") && text.to_lowercase().contains("privacy"));
    let privacy_declared = manifest_value
        .get("privacyPolicyUrl")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
        || readme_has_privacy_link;
    if has_remote && !privacy_declared {
        findings.push(privacy_missing());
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
    let has_warnings = !warnings.is_empty() || findings.iter().any(|f| f.severity == "warning");
    let strict_failure = strict && has_warnings;
    let failed = !manifest_ok || directory_failure.is_some() || strict_failure;
    let code = if failed { 1 } else { 0 };

    let provides = if manifest_ok {
        build_provides(&plugin_dir, &manifest_value, &plugin_name)
    } else {
        Provides::default()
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
                strict,
                strict_failure,
                &provides,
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

    // A missing manifest target stops here: the official CLI prints the manifest
    // error and the verdict without running the directory checks.
    if manifest_missing {
        if manifest_ok {
            println!("√ Validation passed");
        } else {
            println!("× Validation failed");
        }
        return code;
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
    } else if strict_failure {
        println!("× Validation failed (--strict treats warnings as errors)");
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

fn privacy_missing() -> Finding {
    Finding {
        code: "PRIVACY_URL_MISSING",
        title: "No privacy policy URL".to_string(),
        severity: "warning",
        blocking: false,
        file: ".claude-plugin/plugin.json".to_string(),
        field: "privacyPolicyUrl".to_string(),
        message: "This plugin connects to a remote MCP server or HTTP hook but declares no privacy policy URL (plugin.json `privacyPolicyUrl`, or a 'Privacy' link in README).".to_string(),
        fix: Some("Set `privacyPolicyUrl` in plugin.json.".to_string()),
    }
}

fn icon_invalid(file: &str) -> Finding {    Finding {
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

#[derive(Default)]
struct Provides {
    hooks: Vec<Value>,
    mcp_servers: Vec<Value>,
    lsp_servers: Vec<Value>,
    skills: Vec<String>,
    commands: Vec<String>,
    agents: Vec<String>,
    output_styles: Vec<String>,
    named: Vec<Value>,
    unread: Vec<Value>,
}

fn read_json(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
}

fn resolve_rel(dir: &Path, given: &str) -> PathBuf {
    dir.join(given.strip_prefix("./").unwrap_or(given))
}

fn unread_entry(kind: &str, name: &str) -> Value {
    let mut entry = Map::new();
    entry.insert("kind".to_string(), Value::String(kind.to_string()));
    entry.insert("name".to_string(), Value::String(name.to_string()));
    entry.insert("reason".to_string(), Value::String("process".to_string()));
    Value::Object(entry)
}

/// Compute what a plugin provides from its manifest and directory, matching the
/// official validator's `provides`/`hosts.unread` projection.
fn build_provides(dir: &Path, manifest: &Value, plugin: &str) -> Provides {
    let mut provides = Provides::default();

    // hooks (manifest path/object, else default hooks/hooks.json)
    let hooks_value = match manifest.get("hooks") {
        Some(Value::String(path)) => read_json(&resolve_rel(dir, path)),
        Some(value) if value.is_object() => Some(value.clone()),
        _ => {
            let default = dir.join("hooks").join("hooks.json");
            default.is_file().then(|| read_json(&default)).flatten()
        }
    };
    if let Some(hooks) = hooks_value
        && let Some(events) = hooks.get("hooks").and_then(Value::as_object).or_else(|| hooks.as_object())
    {
        let mut seen_events: Vec<String> = Vec::new();
        for (event, groups) in events {
            let Some(groups) = groups.as_array() else { continue };
            for group in groups {
                let matcher = group.get("matcher").and_then(Value::as_str);
                let Some(handlers) = group.get("hooks").and_then(Value::as_array) else {
                    continue;
                };
                for handler in handlers {
                    let mut object = Map::new();
                    object.insert("event".to_string(), Value::String(event.clone()));
                    if let Some(matcher) = matcher {
                        object.insert("matcher".to_string(), Value::String(matcher.to_string()));
                    }
                    object.insert(
                        "type".to_string(),
                        handler.get("type").cloned().unwrap_or(Value::String("command".to_string())),
                    );
                    object.insert(
                        "command".to_string(),
                        handler.get("command").cloned().unwrap_or(Value::String(String::new())),
                    );
                    provides.hooks.push(Value::Object(object));
                    if !seen_events.contains(event) {
                        seen_events.push(event.clone());
                        provides.unread.push(unread_entry("hooks", event));
                    }
                }
            }
        }
    }

    // mcp servers (manifest path/object, else default .mcp.json)
    let mcp_value = match manifest.get("mcpServers") {
        Some(Value::String(path)) => read_json(&resolve_rel(dir, path)),
        Some(value) if value.is_object() => Some(value.clone()),
        _ => {
            let default = dir.join(".mcp.json");
            default.is_file().then(|| read_json(&default)).flatten()
        }
    };
    if let Some(mcp) = mcp_value
        && let Some(servers) = mcp.get("mcpServers").and_then(Value::as_object).or_else(|| mcp.as_object())
    {
        let mut names: Vec<&String> = servers.keys().collect();
        names.sort();
        let mut named_hosts: Vec<(String, Vec<String>)> = Vec::new();
        for name in names {
            let server = &servers[name];
            let kind = server
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or(if server.get("url").is_some() { "http" } else { "stdio" });
            let mut object = Map::new();
            object.insert("name".to_string(), Value::String(name.clone()));
            if kind == "stdio" {
                let Some(command) = server.get("command").and_then(Value::as_str) else {
                    continue;
                };
                object.insert("type".to_string(), Value::String("stdio".to_string()));
                object.insert("target".to_string(), Value::String(command.to_string()));
                object.insert("args".to_string(), server.get("args").cloned().unwrap_or(Value::Array(vec![])));
                provides.mcp_servers.push(Value::Object(object));
                provides.unread.push(unread_entry("mcpServers", name));
                continue;
            } else {
                let target = server.get("url").and_then(Value::as_str).unwrap_or("");
                object.insert("type".to_string(), Value::String(kind.to_string()));
                object.insert("target".to_string(), Value::String(target.to_string()));
                if let Some(host) = url_host(target) {
                    if let Some(entry) = named_hosts.iter_mut().find(|(candidate, _)| candidate == &host) {
                        entry.1.push(name.clone());
                    } else {
                        named_hosts.push((host, vec![name.clone()]));
                    }
                }
            }
            provides.mcp_servers.push(Value::Object(object));
        }
        for (host, sources) in named_hosts {
            let mut object = Map::new();
            object.insert("host".to_string(), Value::String(host));
            object.insert(
                "sources".to_string(),
                Value::Array(
                    sources
                        .into_iter()
                        .map(|name| {
                            let mut source = Map::new();
                            source.insert("type".to_string(), Value::String("mcp".to_string()));
                            source.insert("name".to_string(), Value::String(name));
                            Value::Object(source)
                        })
                        .collect(),
                ),
            );
            provides.named.push(Value::Object(object));
        }
    }

    // lsp servers (manifest path/record)
    let lsp_value = match manifest.get("lspServers") {
        Some(Value::String(path)) => read_json(&resolve_rel(dir, path)),
        Some(value) if value.is_object() => Some(value.clone()),
        _ => None,
    };
    if let Some(lsp) = lsp_value
        && let Some(record) = lsp.get("lspServers").and_then(Value::as_object).or_else(|| lsp.as_object())
    {
        let mut names: Vec<&String> = record.keys().collect();
        names.sort();
        for name in names {
            let server = &record[name];
            let mut object = Map::new();
            object.insert("name".to_string(), Value::String(name.clone()));
            if let Some(command) = server.get("command").and_then(Value::as_str) {
                object.insert("command".to_string(), Value::String(command.to_string()));
            }
            provides.lsp_servers.push(Value::Object(object));
            provides.unread.push(unread_entry("lspServers", name));
        }
    }

    // skills (skills/<dir>/SKILL.md, plus a root SKILL.md meaning the plugin
    // itself is a skill)
    if dir.join("SKILL.md").is_file() {
        provides.skills.push(plugin.to_string());
    }
    if let Ok(entries) = std::fs::read_dir(dir.join("skills")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("SKILL.md").is_file() {
                provides.skills.push(entry.file_name().to_string_lossy().to_string());
            }
        }
    }
    provides.skills.sort();
    let skills: Vec<String> = provides.skills.iter().map(|n| format!("{plugin}:{n}")).collect();
    for name in &skills {
        provides.unread.push(unread_entry("skills", name));
    }
    provides.skills = skills;

    // commands / agents
    provides.commands = collect_markdown(&dir.join("commands"))
        .into_iter()
        .map(|n| format!("{plugin}:{n}"))
        .collect();
    for name in &provides.commands {
        provides.unread.push(unread_entry("commands", name));
    }
    provides.agents = collect_markdown(&dir.join("agents"))
        .into_iter()
        .map(|n| format!("{plugin}:{n}"))
        .collect();

    // output styles
    let mut styles = Vec::new();
    match manifest.get("outputStyles") {
        Some(Value::String(path)) => styles.extend(collect_markdown(&resolve_rel(dir, path))),
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(path) = item.as_str() {
                    styles.extend(collect_markdown(&resolve_rel(dir, path)));
                }
            }
        }
        _ => {}
    }
    styles.sort();
    provides.output_styles = styles.into_iter().map(|n| format!("{plugin}:{n}")).collect();

    provides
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

/// Extract the host from a URL (`https://x.invalid/path` → `x.invalid`).
fn url_host(url: &str) -> Option<String> {
    let rest = url.splitn(2, "://").nth(1).unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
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
    strict: bool,
    strict_failure: bool,
    provides: &Provides,
) -> String {
    let success = manifest_ok && directory_failure.is_none() && !strict_failure;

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

    let provides_value = if manifest_ok {
        let strings = |items: &[String]| Value::Array(items.iter().map(|n| Value::String(n.clone())).collect());
        let mut object = Map::new();
        object.insert("modules".to_string(), Value::Array(vec![]));
        object.insert("hooks".to_string(), Value::Array(provides.hooks.clone()));
        object.insert("mcpServers".to_string(), Value::Array(provides.mcp_servers.clone()));
        object.insert("lspServers".to_string(), Value::Array(provides.lsp_servers.clone()));
        object.insert("monitors".to_string(), Value::Array(vec![]));
        object.insert("skills".to_string(), strings(&provides.skills));
        object.insert("commands".to_string(), strings(&provides.commands));
        object.insert("agents".to_string(), strings(&provides.agents));
        object.insert("outputStyles".to_string(), strings(&provides.output_styles));
        object.insert("themes".to_string(), Value::Array(vec![]));
        object.insert("workflows".to_string(), Value::Array(vec![]));
        object.insert("bin".to_string(), Value::Array(vec![]));
        Value::Object(object)
    } else {
        Value::Null
    };
    let hosts = if manifest_ok {
        let mut hosts = Map::new();
        hosts.insert("named".to_string(), Value::Array(provides.named.clone()));
        hosts.insert("unread".to_string(), Value::Array(provides.unread.clone()));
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
    root.insert("strict".to_string(), Value::Bool(strict));
    root.insert("target".to_string(), Value::String(target.to_string()));
    root.insert("manifest".to_string(), Value::Object(manifest));
    root.insert("contents".to_string(), Value::Array(vec![]));
    root.insert("provides".to_string(), provides_value);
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
    // A non-existent path is treated as the manifest target itself (official
    // prints `Validating plugin manifest: <path>` and `File not found: <path>`).
    if !absolute.exists() {
        return (absolute.clone(), absolute);
    }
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
