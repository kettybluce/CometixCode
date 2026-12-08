//! Maps to: CC 2.1.332 `purge` command.
//!
//! Deletes one project's Claude Code state from this computer only: the
//! transcript/memory directory under `<configHome>/projects/<sanitized>` and
//! the `projects[<path>]` entry in `~/.claude.json`. `--all` targets every
//! project. `--dry-run` prints the plan without deleting; `-y/--yes` skips the
//! confirmation; `-i/--interactive` prompts per item.
//!
//! Output lines, item counting, and error text mirror the shipped binary so a
//! real-binary acceptance test can compare the envelope and side effects.

use std::path::PathBuf;

const HELP: &str = "Usage: cometix purge [options] [path]

Delete a project's Claude Code data (transcripts, tasks, file history, and its
entry in ~/.claude.json) from this computer only

Options:
  --all              Delete data for every project (can't be used with [path])
  --dry-run          List what would be deleted without deleting anything
  -h, --help         Display help for command
  -i, --interactive  Ask before deleting each item
  -y, --yes          Skip confirmation prompt";

#[derive(Debug, Default, PartialEq, Eq)]
struct PurgeOptions {
    all: bool,
    dry_run: bool,
    interactive: bool,
    yes: bool,
    path: Option<String>,
}

/// A single directory deletion target with its descriptive continuation line.
#[derive(Debug, PartialEq, Eq)]
struct DirItem {
    path: PathBuf,
    description: &'static str,
}

/// A fully resolved purge plan. Building it never mutates disk.
#[derive(Debug, PartialEq, Eq)]
struct PurgePlan {
    /// Title shown in `Purge plan for <title>:` (`<path>` or `all projects`).
    title: String,
    /// Suffix used in prompts and the final line (`for <path>` / `across all projects`).
    scope_suffix: String,
    dir: Option<DirItem>,
    /// Original `projects` keys (as stored in `.claude.json`) to remove.
    configs: Vec<String>,
}

impl PurgePlan {
    fn item_count(&self) -> usize {
        usize::from(self.dir.is_some()) + self.configs.len()
    }

    /// Render the plan block up to and including the shared footer line.
    /// The caller appends the dry-run / confirmation / result line.
    fn render(&self) -> String {
        let mut out = String::new();
        out.push('\n');
        out.push_str(&format!("Purge plan for {}:\n", self.title));
        out.push('\n');
        if let Some(dir) = &self.dir {
            out.push_str(&format!("  dir:    {}\n", dir.path.display()));
            out.push_str(&format!("           {}\n", dir.description));
        }
        for key in &self.configs {
            out.push_str(&format!("  config: projects[\"{key}\"]\n"));
            out.push_str(
                "           project entry in ~/.claude.json (trust, history, MCP servers)\n",
            );
        }
        out.push('\n');
        out.push('\n');
        out.push_str(
            "Purging deletes data only on this computer, not anything stored by Anthropic.\n",
        );
        out
    }
}

/// Maps to: CC `purge` commander entry. Returns `None` when argv is not this
/// subcommand.
pub fn maybe_run_purge_cli(argv: &[String]) -> Option<i32> {
    let index = argv.iter().position(|arg| arg == "purge")?;
    Some(run_purge(&argv[index + 1..]))
}

/// Parse `purge` arguments. Returns `Err(msg)` for a commander-level failure
/// (already formatted for stderr).
fn parse_options(args: &[String]) -> Result<PurgeOptions, String> {
    let mut options = PurgeOptions::default();
    let mut options_done = false;
    let mut positionals: Vec<String> = Vec::new();

    for arg in args {
        if options_done {
            positionals.push(arg.clone());
            continue;
        }
        match arg.as_str() {
            "--" => options_done = true,
            "-h" | "--help" => {
                // Help precedence is handled before parsing; keep this arm so a
                // stray help token is not treated as unknown.
            }
            "--all" => options.all = true,
            "--dry-run" => options.dry_run = true,
            "-i" | "--interactive" => options.interactive = true,
            "-y" | "--yes" => options.yes = true,
            other if other.starts_with('-') => {
                return Err(format!("error: unknown option '{other}'"));
            }
            _ => positionals.push(arg.clone()),
        }
    }

    if positionals.len() > 1 {
        return Err(format!(
            "error: too many arguments for 'purge'. Expected 1 argument but got {}.",
            positionals.len()
        ));
    }
    options.path = positionals.into_iter().next();
    Ok(options)
}

fn run_purge(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{HELP}");
        return 0;
    }
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    if options.all && options.path.is_some() {
        // Maps to: CC's unabbreviated mutual-exclusion error (no `error: ` prefix).
        eprintln!("Cannot specify both a path and --all.");
        return 1;
    }

    // With no explicit path and not `--all`, purge confirms against the current
    // directory and needs the keyboard; the official CLI refuses on a non-TTY
    // even with --dry-run/-y/-i.
    if !options.all && options.path.is_none() && !{
        use std::io::IsTerminal;
        std::io::stdin().is_terminal()
    } {
        eprintln!("CometixCode can't read the keyboard here: stdin is not a terminal (it is piped, redirected, or supplied by the program that launched cometix), and on Windows it can't fall back to the console for input yet.");
        eprintln!("Run cometix directly in Windows Terminal, PowerShell, or Command Prompt, without piping or redirecting its input.");
        eprintln!("Or name a project path, without -i: cometix purge <path>. Add --dry-run to see what it would delete.");
        return 1;
    }

    let plan = match build_plan(&options) {
        Ok(plan) => plan,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };

    print!("{}", plan.render());
    let count = plan.item_count();

    if options.dry_run {
        println!("Dry run: {count} item(s) would be deleted.");
        return 0;
    }

    let read_yes = |prompt: &str| -> bool {
        print!("{prompt}");
        use std::io::{BufRead as _, Write as _};
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(_) => {
                let answer = line.trim();
                answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")
            }
            Err(_) => false,
        }
    };

    if options.interactive {
        let mut deleted = 0usize;
        if let Some(dir) = &plan.dir
            && read_yes("Delete the project transcripts directory? [y/N] ")
        {
            if let Err(error) = std::fs::remove_dir_all(&dir.path) {
                eprintln!("{error}");
                return 1;
            }
            deleted += 1;
        }
        if !plan.configs.is_empty()
            && read_yes("Delete the project entry from ~/.claude.json? [y/N] ")
        {
            if let Err(error) = remove_config_entries(&plan.configs) {
                eprintln!("{error}");
                return 1;
            }
            deleted += plan.configs.len();
        }
        println!("Purged {deleted} item(s) {}.", plan.scope_suffix);
        return 0;
    }

    if options.yes {
        match delete_plan(&plan) {
            Ok(()) => {
                println!("Purged {count} item(s) {}.", plan.scope_suffix);
                0
            }
            Err(error) => {
                eprintln!("{error}");
                1
            }
        }
    } else {
        let prompt = format!(
            "Delete {count} item(s) {} from this computer? This can't be undone. [y/N] ",
            plan.scope_suffix
        );
        if read_yes(&prompt) {
            match delete_plan(&plan) {
                Ok(()) => {
                    println!("Purged {count} item(s) {}.", plan.scope_suffix);
                    0
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        } else {
            eprintln!("Aborted.");
            1
        }
    }
}

fn build_plan(options: &PurgeOptions) -> Result<PurgePlan, String> {
    let cfg_home = crate::utils::env_utils::get_claude_config_home_dir();
    let projects = crate::utils::config::load_global_config().projects;

    if options.all {
        let projects_dir = crate::utils::session_storage::get_projects_dir();
        let mut keys: Vec<String> = projects.keys().cloned().collect();
        keys.sort();
        let dir = projects_dir.exists().then(|| DirItem {
            path: projects_dir.clone(),
            description: "all project transcripts (.jsonl) and memory/",
        });
        if dir.is_none() && keys.is_empty() {
            return Err(format!(
                "No Claude Code project data found under {}.",
                cfg_home.display()
            ));
        }
        return Ok(PurgePlan {
            title: "all projects".to_string(),
            scope_suffix: "across all projects".to_string(),
            dir,
            configs: keys,
        });
    }

    let raw = options.path.clone().unwrap_or_else(|| {
        crate::utils::config::get_project_path_for_config()
            .to_string_lossy()
            .into_owned()
    });
    let canonical = std::fs::canonicalize(&raw)
        .map(|path| strip_verbatim_prefix(&path.to_string_lossy()))
        .unwrap_or_else(|_| raw.clone());
    let raw_stripped = strip_verbatim_prefix(&raw);

    // The transcript directory is named from `sanitize_path` of the project
    // path. Try the path as given first (that is what CC stores for an
    // explicitly named project), then the canonical form (the default-cwd git
    // root), so both spellings resolve to the same on-disk directory.
    let mut dir_candidates = Vec::new();
    for candidate in [&raw, &raw_stripped, &canonical] {
        let dir = crate::utils::session_storage::get_project_dir(candidate);
        if !dir_candidates.contains(&dir) {
            dir_candidates.push(dir);
        }
    }
    let project_dir = dir_candidates.iter().find(|dir| dir.exists()).cloned();

    let normalized_targets = [
        crate::utils::config::normalize_project_path(&raw),
        crate::utils::config::normalize_project_path(&raw_stripped),
        crate::utils::config::normalize_project_path(&canonical),
    ];
    let config_key = projects
        .keys()
        .find(|key| {
            let normalized = crate::utils::config::normalize_project_path(key);
            normalized_targets.contains(&normalized)
        })
        .cloned();

    let dir = project_dir.map(|path| DirItem {
        path,
        description: "project transcripts (.jsonl) and memory/",
    });
    let configs: Vec<String> = config_key.into_iter().collect();
    if dir.is_none() && configs.is_empty() {
        return Err(format!(
            "No Claude Code project data found for {raw} under {}.",
            cfg_home.display()
        ));
    }
    Ok(PurgePlan {
        title: raw.clone(),
        scope_suffix: format!("for {raw}"),
        dir,
        configs,
    })
}

fn delete_plan(plan: &PurgePlan) -> anyhow::Result<()> {
    if let Some(dir) = &plan.dir {
        std::fs::remove_dir_all(&dir.path)?;
    }
    remove_config_entries(&plan.configs)
}

fn remove_config_entries(keys: &[String]) -> anyhow::Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    crate::utils::config::save_global_config(|config| {
        for key in keys {
            config.projects.remove(key);
        }
    })
}

/// Drop a Windows verbatim (`\\?\`) path prefix so directory names computed
/// from a canonicalized path match the plain form used elsewhere.
fn strip_verbatim_prefix(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_contract_lists_official_options() {
        assert!(HELP.starts_with("Usage: cometix purge [options] [path]"));
        assert!(HELP.contains("--all              Delete data for every project"));
        assert!(HELP.contains("--dry-run          List what would be deleted"));
        assert!(HELP.contains("-i, --interactive  Ask before deleting each item"));
        assert!(HELP.contains("-y, --yes          Skip confirmation prompt"));
    }

    #[test]
    fn parse_options_recognizes_flags_and_path() {
        let opts = parse_options(&[
            "--all".to_string(),
            "--dry-run".to_string(),
            "-i".to_string(),
            "-y".to_string(),
        ])
        .unwrap();
        assert!(opts.all && opts.dry_run && opts.interactive && opts.yes);
        assert_eq!(opts.path, None);

        let opts = parse_options(&["some/path".to_string()]).unwrap();
        assert_eq!(opts.path.as_deref(), Some("some/path"));

        // `--` ends option parsing so a dash-prefixed token becomes the path.
        let opts = parse_options(&["--".to_string(), "--weird".to_string()]).unwrap();
        assert_eq!(opts.path.as_deref(), Some("--weird"));
    }

    #[test]
    fn parse_options_rejects_unknown_and_extra_positionals() {
        assert_eq!(
            parse_options(&["--bogus".to_string()]).unwrap_err(),
            "error: unknown option '--bogus'"
        );
        assert_eq!(
            parse_options(&["a".to_string(), "b".to_string()]).unwrap_err(),
            "error: too many arguments for 'purge'. Expected 1 argument but got 2."
        );
    }

    #[test]
    fn plan_renders_dir_and_config_lines_with_official_indentation() {
        let plan = PurgePlan {
            title: "C:/proj".to_string(),
            scope_suffix: "for C:/proj".to_string(),
            dir: Some(DirItem {
                path: PathBuf::from("C:/cfg/projects/C--proj"),
                description: "project transcripts (.jsonl) and memory/",
            }),
            configs: vec!["C:/proj".to_string()],
        };
        assert_eq!(plan.item_count(), 2);
        let rendered = plan.render();
        let expected = "\nPurge plan for C:/proj:\n\n  dir:    C:/cfg/projects/C--proj\n           project transcripts (.jsonl) and memory/\n  config: projects[\"C:/proj\"]\n           project entry in ~/.claude.json (trust, history, MCP servers)\n\n\nPurging deletes data only on this computer, not anything stored by Anthropic.\n";
        assert_eq!(rendered, expected);
    }

    #[test]
    fn all_plan_renders_all_projects_title_and_dir_description() {
        let plan = PurgePlan {
            title: "all projects".to_string(),
            scope_suffix: "across all projects".to_string(),
            dir: Some(DirItem {
                path: PathBuf::from("C:/cfg/projects"),
                description: "all project transcripts (.jsonl) and memory/",
            }),
            configs: vec!["C:/a".to_string(), "C:/b".to_string()],
        };
        assert_eq!(plan.item_count(), 3);
        let rendered = plan.render();
        assert!(rendered.starts_with("\nPurge plan for all projects:\n\n  dir:    C:/cfg/projects\n           all project transcripts (.jsonl) and memory/\n"));
        assert!(rendered.contains("  config: projects[\"C:/a\"]\n"));
        assert!(rendered.contains("  config: projects[\"C:/b\"]\n"));
    }
}
