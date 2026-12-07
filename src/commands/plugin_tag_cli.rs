//! Shell `plugin tag` command.
//!
//! Maps to: CC `plugin tag`. Reads `<path>/.claude-plugin/plugin.json`, emits
//! manifest warnings, and creates the annotated `<name>--v<version>` git tag.
//! Supports `--dry-run`, `-f/--force`, `-m/--message` (`%s` = version),
//! `--push`, and `--remote`.
//!
//! Boundary: the enclosing-marketplace agreement check and `--push` network
//! behavior are not exercised locally (a standalone plugin with no enclosing
//! marketplace is the common case).

use std::path::{Path, PathBuf};
use std::process::Command;

const TAG_HELP: &str = "Usage: cometix plugin tag [options] [path]

Create a {name}--v{version} git tag for a plugin release, validating that
plugin.json and any enclosing marketplace entry agree

Options:
  --dry-run            Print what would be tagged without creating it
  -f, --force          Skip the dirty-working-tree and tag-already-exists checks
  -h, --help           Display help for command
  -m, --message <msg>  Tag annotation message (use %s for the version)
  --push               Push the tag to --remote after creating it
  --remote <name>      Remote to push to with --push (default: \"origin\")";

#[derive(Default)]
struct TagOptions {
    dry_run: bool,
    force: bool,
    message: Option<String>,
    push: bool,
    remote: Option<String>,
    path: Option<String>,
}

pub fn run_plugin_tag(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{TAG_HELP}");
        return 0;
    }
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };

    let root = match &options.path {
        Some(path) => PathBuf::from(path),
        None => std::env::current_dir().unwrap_or_default(),
    };
    // Canonicalize for an absolute path, then strip the Windows verbatim
    // (`\\?\`) prefix so display matches the official output.
    let root = std::fs::canonicalize(&root).unwrap_or(root);
    let root_display = root.to_string_lossy().into_owned();
    let root = PathBuf::from(
        root_display
            .strip_prefix(r"\\?\")
            .unwrap_or(&root_display)
            .to_string(),
    );
    let sep = std::path::MAIN_SEPARATOR;
    let rel_manifest = format!(".claude-plugin{sep}plugin.json");
    // A `[path]` that does not exist is reported as such (official message),
    // before looking for the manifest.
    if !root.exists() {
        let abs = if root.is_absolute() {
            root.clone()
        } else {
            std::env::current_dir().unwrap_or_default().join(&root)
        };
        let display = abs.to_string_lossy().into_owned();
        let display = display.strip_prefix(r"\\?\").unwrap_or(&display);
        println!("× Path not found: {display}");
        return 1;
    }
    let manifest = root.join(".claude-plugin").join("plugin.json");

    let Ok(text) = std::fs::read_to_string(&manifest) else {
        println!("× No plugin manifest found. Expected {}.", manifest.display());
        return 1;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        println!("× Failed to parse plugin.json: not valid JSON");
        return 1;
    };

    let name = value.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let description = value
        .get("description")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let has_author = author_present(&value);

    if version.is_none() {
        println!(
            "‼ {rel_manifest}: No version specified. Consider adding a version following semver (e.g., \"1.0.0\")"
        );
    }
    if description.is_none() {
        println!(
            "‼ {rel_manifest}: No description provided. Adding a description helps users understand what your plugin does"
        );
    }
    if !has_author {
        println!(
            "‼ {rel_manifest}: No author information provided. Consider adding author details for plugin attribution"
        );
    }

    let Some(version) = version else {
        println!(
            "× No version to tag. Set \"version\" in {rel_manifest}. Tags are only used for dependency version constraints, which require an explicit semver — the git-SHA fallback does not need a tag."
        );
        return 1;
    };
    let tag = format!("{name}--v{version}");

    if !options.force {
        let dirty = git_status_paths(&root);
        if !dirty.is_empty() {
            let mut line = String::from(
                "× Uncommitted changes affecting this release — commit them first so the tag points at the version you intend to release (or use --force):",
            );
            for file in &dirty {
                line.push_str(&format!("   {file}"));
            }
            println!("{line}");
            return 1;
        }
        if tag_exists(&root, &tag) {
            println!(
                "× Tag \"{tag}\" already exists locally. Bump the version in plugin.json, or re-run with --force to move the tag."
            );
            return 1;
        }
    }

    let message = options
        .message
        .as_deref()
        .map(|m| m.replace("%s", version))
        .unwrap_or_else(|| format!("{name} {version}"));

    println!("Plugin:  {name}");
    println!("Version: {version} (from plugin.json)");
    println!("Tag:     {tag}");
    println!();

    let tag_flag = if options.force { "-f " } else { "" };
    let push_force = if options.force { "--force " } else { "" };
    let remote = options.remote.as_deref().unwrap_or("origin");

    if options.dry_run {
        println!("√ Dry run — would create tag {tag} at HEAD in {}", root.display());
        println!("  git -C {} tag {tag_flag}-a {tag} -m \"{message}\"", root.display());
        println!("  git -C {} push {push_force}{remote} refs/tags/{tag}", root.display());
        println!();
        return 0;
    }

    if let Err(error) = create_tag(&root, &tag, &message, options.force) {
        println!("× Failed to create tag {tag}: {error}");
        return 1;
    }
    if options.push
        && let Err(error) = push_tag(&root, &tag, remote, options.force)
    {
        println!("× Tag {tag} created, but push failed: {error}");
        return 1;
    }
    println!("√ Created tag {tag}");
    println!(
        "  Push with: git -C {} push {push_force}{remote} refs/tags/{tag}",
        root.display()
    );
    println!();
    0
}

fn parse(args: &[String]) -> Result<TagOptions, String> {
    let mut options = TagOptions::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--dry-run" => options.dry_run = true,
            "-f" | "--force" => options.force = true,
            "--push" => options.push = true,
            "-m" | "--message" => {
                index += 1;
                options.message = args.get(index).cloned();
            }
            other if other.starts_with("--message=") => {
                options.message = Some(other["--message=".len()..].to_string());
            }
            "--remote" => {
                index += 1;
                options.remote = args.get(index).cloned();
            }
            other if other.starts_with("--remote=") => {
                options.remote = Some(other["--remote=".len()..].to_string());
            }
            other if other.starts_with('-') => {
                return Err(format!("error: unknown option '{other}'"));
            }
            _ => {
                if options.path.is_none() {
                    options.path = Some(arg.clone());
                }
            }
        }
        index += 1;
    }
    Ok(options)
}

fn author_present(value: &serde_json::Value) -> bool {
    match value.get("author") {
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Object(object)) => object
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false),
        _ => false,
    }
}

fn git(root: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
}

fn git_status_paths(root: &Path) -> Vec<String> {
    let Ok(output) = git(root, &["status", "--porcelain"]) else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.len() > 3)
        .map(|line| line[3..].trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

fn tag_exists(root: &Path, tag: &str) -> bool {
    git(root, &["tag", "-l", tag])
        .map(|output| output.status.success() && !String::from_utf8_lossy(&output.stdout).trim().is_empty())
        .unwrap_or(false)
}

fn create_tag(root: &Path, tag: &str, message: &str, force: bool) -> Result<(), String> {
    let mut args = vec!["tag"];
    if force {
        args.push("-f");
    }
    args.extend(["-a", tag, "-m", message]);
    let output = git(root, &args).map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

fn push_tag(root: &Path, tag: &str, remote: &str, force: bool) -> Result<(), String> {
    let mut args = vec!["push"];
    if force {
        args.push("--force");
    }
    let refspec = format!("refs/tags/{tag}");
    args.push(remote);
    args.push(&refspec);
    let output = git(root, &args).map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_collects_flags() {
        let args: Vec<String> = ["--dry-run", "-f", "-m", "Release %s", "--push", "--remote", "up", "some/path"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let options = parse(&args).unwrap();
        assert!(options.dry_run && options.force && options.push);
        assert_eq!(options.message.as_deref(), Some("Release %s"));
        assert_eq!(options.remote.as_deref(), Some("up"));
        assert_eq!(options.path.as_deref(), Some("some/path"));
    }

    #[test]
    fn author_presence_variants() {
        assert!(author_present(&serde_json::json!({"author": {"name": "Me"}})));
        assert!(author_present(&serde_json::json!({"author": "Me <me@x>"})));
        assert!(!author_present(&serde_json::json!({"author": {"name": ""}})));
        assert!(!author_present(&serde_json::json!({})));
    }
}
