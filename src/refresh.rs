//! Brings files installed outside the binary up to date with this version.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::cli::CompletionShell;

const SKILL: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../skills/nook/SKILL.md")),
    (
        "references/compose.md",
        include_str!("../skills/nook/references/compose.md"),
    ),
    (
        "references/configuration.md",
        include_str!("../skills/nook/references/configuration.md"),
    ),
    (
        "references/recovery.md",
        include_str!("../skills/nook/references/recovery.md"),
    ),
    (
        "references/verification.md",
        include_str!("../skills/nook/references/verification.md"),
    ),
    (
        "references/workspaces.md",
        include_str!("../skills/nook/references/workspaces.md"),
    ),
];

/// Only touches what is already there: nothing is installed for the first time.
/// Agent skills may hold the user's edits, so they are rewritten only on request.
pub(crate) fn execute(update_skill: bool, output: &mut impl Write, errors: &mut impl Write) -> i32 {
    let mut failed = false;
    let mut report = |path: &Path, result: io::Result<bool>| match result {
        Ok(true) => {
            let _ = writeln!(output, "refreshed {}", path.display());
        }
        Ok(false) => {}
        Err(error) => {
            failed = true;
            let _ = writeln!(
                errors,
                "warning: cannot refresh {}: {error}",
                path.display()
            );
        }
    };
    for (shell, path) in completion_files() {
        if path.is_file() {
            let result = crate::cli::completion_script(shell)
                .and_then(|script| replace_if_changed(&path, &script));
            report(&path, result);
        }
    }
    let mut outdated = Vec::new();
    for directory in skill_directories() {
        if !is_outdated(&directory) {
            continue;
        }
        if update_skill {
            report(&directory, write_skill(&directory));
        } else {
            outdated.push(directory);
        }
    }
    for directory in outdated {
        let _ = writeln!(
            output,
            "the Nook agent skill in {} differs from this version; run `nook refresh --skill` to update it",
            directory.display()
        );
    }
    i32::from(failed)
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

// The paths written by install.sh and install.ps1.
fn completion_files() -> Vec<(CompletionShell, PathBuf)> {
    if cfg!(windows) {
        return variable("LOCALAPPDATA")
            .map(|data| {
                (
                    CompletionShell::PowerShell,
                    data.join("Nook/completions/nook.ps1"),
                )
            })
            .into_iter()
            .collect();
    }
    let Some(data) = variable("XDG_DATA_HOME").or_else(|| home().map(|h| h.join(".local/share")))
    else {
        return Vec::new();
    };
    vec![
        (
            CompletionShell::Bash,
            data.join("bash-completion/completions/nook"),
        ),
        (CompletionShell::Zsh, data.join("zsh/site-functions/_nook")),
    ]
}

fn skill_directories() -> Vec<PathBuf> {
    let Some(home) = home() else {
        return Vec::new();
    };
    [
        ".agents/skills/nook",
        ".claude/skills/nook",
        ".config/opencode/skills/nook",
    ]
    .iter()
    .map(|relative| home.join(relative))
    .collect()
}

fn is_outdated(directory: &Path) -> bool {
    // A linked skill is managed by whoever linked it, possibly a source checkout.
    let is_link = fs::symlink_metadata(directory).is_ok_and(|m| m.file_type().is_symlink());
    let installed = fs::read_to_string(directory.join("SKILL.md"))
        .is_ok_and(|text| text.lines().any(|line| line == "name: nook"));
    !is_link
        && installed
        && SKILL.iter().any(|(name, contents)| {
            fs::read(directory.join(name)).map_or(true, |current| current != contents.as_bytes())
        })
}

fn write_skill(directory: &Path) -> io::Result<bool> {
    fs::create_dir_all(directory.join("references"))?;
    let mut changed = false;
    for (name, contents) in SKILL {
        changed |= replace_if_changed(&directory.join(name), contents.as_bytes())?;
    }
    Ok(changed)
}

/// Keeps the previous content next to the file, so local edits are recoverable.
fn replace_if_changed(path: &Path, contents: &[u8]) -> io::Result<bool> {
    match fs::read(path) {
        Ok(current) if current == contents => return Ok(false),
        Ok(current) => {
            let mut backup: OsString = path.into();
            backup.push(".bak");
            fs::write(backup, current)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::write(path, contents)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn embeds_every_skill_reference() {
        let references = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/nook/references");
        for entry in fs::read_dir(references).unwrap() {
            let name = format!(
                "references/{}",
                entry.unwrap().file_name().to_string_lossy()
            );
            assert!(
                SKILL.iter().any(|(known, _)| *known == name),
                "{name} is not embedded"
            );
        }
    }

    use super::*;
}
