//! Shell `plugin init|new` command.
//!
//! Maps to: CC `plugin init`. Scaffolds `~/.claude/skills/<name>/` with
//! `.claude-plugin/plugin.json` and `SKILL.md`, and (with `--with`) example
//! component files. `agents`, `hooks`, and `mcp` use the exact official
//! templates; `skills`, `lsp`, `output-style`, and `channel` are accepted but
//! their templates are a later slice (the base plugin is still created).

use std::path::{Path, PathBuf};

const INIT_HELP: &str = "Usage: cometix plugin init|new [options] <name>

Scaffold a new plugin at ~/.claude/skills/<name>/ (auto-loads next session as
<name>@skills-dir)

Options:
  --author <name>         Author name (default: git config user.name)
  --author-email <email>  Author email (default: git config user.email)
  --description <text>    Manifest description
  -f, --force             Overwrite an existing .claude-plugin/ at the target
  -h, --help              Display help for command
  --with <components...>  Also scaffold: skills, agents, hooks, mcp, lsp,
                          output-style, channel";

#[derive(Default)]
struct InitOptions {
    name: Option<String>,
    author: Option<String>,
    author_email: Option<String>,
    description: Option<String>,
    force: bool,
    with: Vec<String>,
}

/// Maps to: CC `plugin init|new` CLI entry. Returns the process exit code.

/// Render `path` for display, abbreviating the user's home directory to `~`
/// (as the official CLI does) and dropping a Windows verbatim prefix. The old
/// code abbreviated the config directory instead, which printed `~/skills/<n>`
/// rather than `~/.claude/skills/<n>`.
fn abbreviate_home(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().into_owned();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
    for key in ["USERPROFILE", "HOME"] {
        if let Some(home) = std::env::var_os(key) {
            let home = home.to_string_lossy().replace('/', "\\");
            if !home.is_empty() && text.starts_with(&home) {
                return format!("~{}", &text[home.len()..]);
            }
        }
    }
    text
}

pub fn run_plugin_init(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{INIT_HELP}");
        return 0;
    }
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let Some(name) = options.name.as_deref() else {
        eprintln!("error: missing required argument 'name'");
        return 1;
    };

    let target = crate::utils::env_utils::get_claude_config_home_dir()
        .join("skills")
        .join(name);
    let meta_dir = target.join(".claude-plugin");
    if meta_dir.exists() && !options.force {
        eprintln!(
            "× {} already exists. Use --force to overwrite.",
            meta_dir.display()
        );
        return 1;
    }

    if let Err(error) = scaffold(&target, name, &options) {
        eprintln!("× Failed to create plugin \"{name}\": {error}");
        return 1;
    }

    let display = abbreviate_home(&target);
    println!("√ Created plugin \"{name}\" at {display}");
    println!(
        "  It will auto-load next session as {name}@skills-dir. Run /reload-plugins to load it now."
    );
    println!("  Disable: cometix plugin disable {name}@skills-dir. Remove: delete the directory.");
    0
}

fn parse(args: &[String]) -> Result<InitOptions, String> {
    let mut options = InitOptions::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "-f" | "--force" => options.force = true,
            "--author" => {
                index += 1;
                options.author = args.get(index).cloned();
            }
            "--author-email" => {
                index += 1;
                options.author_email = args.get(index).cloned();
            }
            "--description" => {
                index += 1;
                options.description = args.get(index).cloned();
            }
            "--with" => {
                index += 1;
                while let Some(value) = args.get(index) {
                    if value.starts_with('-') {
                        break;
                    }
                    for part in value.split(',') {
                        if !part.is_empty() {
                            options.with.push(part.to_string());
                        }
                    }
                    index += 1;
                }
                index -= 1;
            }
            other if other.starts_with('-') => {
                return Err(format!("error: unknown option '{other}'"));
            }
            _ => {
                if options.name.is_none() {
                    options.name = Some(arg.clone());
                }
            }
        }
        index += 1;
    }
    Ok(options)
}

fn scaffold(target: &Path, name: &str, options: &InitOptions) -> std::io::Result<()> {
    std::fs::create_dir_all(target.join(".claude-plugin"))?;
    std::fs::write(target.join(".claude-plugin").join("plugin.json"), plugin_json(name, options))?;
    std::fs::write(target.join("SKILL.md"), skill_md(name))?;

    for component in &options.with {
        match component.as_str() {
            "agents" => {
                std::fs::create_dir_all(target.join("agents"))?;
                std::fs::write(target.join("agents").join("example.md"), AGENT_EXAMPLE)?;
            }
            "hooks" => {
                std::fs::create_dir_all(target.join("hooks"))?;
                std::fs::create_dir_all(target.join("hooks-handlers"))?;
                std::fs::write(target.join("hooks").join("hooks.json"), HOOKS_JSON)?;
                std::fs::write(
                    target.join("hooks-handlers").join("on-session-start.ts"),
                    HOOK_HANDLER_TS,
                )?;
            }
            "mcp" => {
                std::fs::write(target.join(".mcp.json"), MCP_JSON)?;
            }
            "skills" => {
                std::fs::create_dir_all(target.join("skills").join("example"))?;
                std::fs::write(
                    target.join("skills").join("example").join("SKILL.md"),
                    skill_md("example"),
                )?;
            }
            // lsp / output-style / channel: accepted; templates later.
            _ => {}
        }
    }
    Ok(())
}

/// Read a value from `git config --get <key>` (used for the author defaults, as
/// the official CLI does). Returns `None` when git is absent or the key is unset.
fn git_config(key: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["config", "--get", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn plugin_json(name: &str, options: &InitOptions) -> String {
    let author = options
        .author
        .clone()
        .or_else(|| git_config("user.name"))
        .unwrap_or_default();
    let email = options
        .author_email
        .clone()
        .or_else(|| git_config("user.email"))
        .unwrap_or_default();
    let description = options
        .description
        .clone()
        .unwrap_or_else(|| "TODO: describe what this plugin provides".to_string());
    format!(
        "{{\n  \"$schema\": \"https://anthropic.com/claude-code/plugin.schema.json\",\n  \"name\": \"{name}\",\n  \"version\": \"0.1.0\",\n  \"description\": \"{description}\",\n  \"author\": {{\n    \"name\": \"{author}\",\n    \"email\": \"{email}\"\n  }},\n  \"skills\": [\n    \"./\"\n  ]\n}}\n"
    )
}

fn skill_md(name: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: TODO — describe WHEN Claude should use this. Include trigger phrases users\n  might say (\"do X\", \"set up Y\", \"review Z\"). Be specific; this string is what Claude\n  matches the user's request against.\n---\n\n# {name}\n\nTODO: what this skill does, and the steps Claude should take.\n"
    )
}

const AGENT_EXAMPLE: &str = "---\nname: example\ndescription: TODO — when should Claude delegate to this subagent?\ntools:\n  - Read\n  - Grep\n---\n\nTODO: system prompt for the subagent.\n";

const HOOKS_JSON: &str = "{\n  \"hooks\": {\n    \"SessionStart\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"bun \\\"${CLAUDE_PLUGIN_ROOT}/hooks-handlers/on-session-start.ts\\\"\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";

const HOOK_HANDLER_TS: &str = "#!/usr/bin/env bun\n// SessionStart hook handler. Reads the event from stdin, writes a JSON result\n// to stdout. Swap \"bun\" for \"node\" or \"python3\" in hooks/hooks.json if your\n// users' environment lacks bun.\nconst input = await new Response(Bun.stdin.stream()).text()\nconst event = JSON.parse(input)\nprocess.stdout.write(JSON.stringify({}))\n";

const MCP_JSON: &str = "{\n  \"mcpServers\": {\n    \"example-remote\": {\n      \"type\": \"http\",\n      \"url\": \"https://example.com/mcp\"\n    },\n    \"example-local\": {\n      \"command\": \"npx\",\n      \"args\": [\n        \"<your-mcp-server-package>\"\n      ]\n    }\n  }\n}\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_json_template_matches_official_shape() {
        let options = InitOptions {
            author: Some("Me".to_string()),
            author_email: Some("me@x.com".to_string()),
            description: Some("A demo plugin".to_string()),
            ..Default::default()
        };
        let json = plugin_json("demo", &options);
        assert!(json.starts_with("{\n  \"$schema\": \"https://anthropic.com/claude-code/plugin.schema.json\",\n  \"name\": \"demo\",\n  \"version\": \"0.1.0\",\n"));
        assert!(json.contains("\"description\": \"A demo plugin\""));
        assert!(json.contains("\"author\": {\n    \"name\": \"Me\",\n    \"email\": \"me@x.com\"\n  }"));
        assert!(json.contains("\"skills\": [\n    \"./\"\n  ]"));
    }

    #[test]
    fn skill_md_template_has_frontmatter_and_body() {
        let md = skill_md("demo");
        assert!(md.starts_with("---\nname: demo\ndescription: TODO — describe WHEN"));
        assert!(md.ends_with("TODO: what this skill does, and the steps Claude should take.\n"));
        assert!(md.contains("\n# demo\n\n"));
    }

    #[test]
    fn parse_collects_flags_and_with_list() {
        let args: Vec<String> = [
            "demo", "--author", "Me", "--author-email", "me@x.com", "--description", "d",
            "--with", "agents", "hooks,mcp", "-f",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let options = parse(&args).unwrap();
        assert_eq!(options.name.as_deref(), Some("demo"));
        assert_eq!(options.author.as_deref(), Some("Me"));
        assert!(options.force);
        assert_eq!(options.with, vec!["agents", "hooks", "mcp"]);
    }
}
