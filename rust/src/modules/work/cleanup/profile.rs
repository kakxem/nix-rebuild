//! Home Manager replaces home-manager-path in the user's separate Nix profile.
//! Its remove/install pair leaves an empty generation and a populated one.

use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn profile_dir() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/state")))?;
    Some(state.join("nix/profiles"))
}

#[derive(PartialEq)]
enum Contents {
    Empty,
    Home,
    Other,
}

fn contents(path: &Path) -> Contents {
    let manifest = fs::read(path.join("manifest.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    match manifest
        .as_ref()
        .and_then(|m| m.get("elements"))
        .and_then(|e| e.as_object())
    {
        Some(entries) if entries.is_empty() => Contents::Empty,
        Some(entries) if entries.len() == 1 && entries.contains_key("home-manager-path") => {
            Contents::Home
        }
        _ => Contents::Other,
    }
}

pub(super) fn obsolete(dir: &Path, keep: usize) -> std::io::Result<Vec<String>> {
    let profile = dir.join("profile");
    if !profile.try_exists()? || contents(&profile) != Contents::Home {
        return Ok(Vec::new());
    }
    let current = fs::read_link(&profile)?;
    let mut ids = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("profile-"))
            .and_then(|s| s.strip_suffix("-link"))
            .and_then(|s| s.parse::<u64>().ok())
            && entry.file_type()?.is_symlink()
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    let mut retained = 0;
    let mut doomed = Vec::new();
    let mut installed = None;
    for id in ids.into_iter().rev() {
        let name = format!("profile-{id}-link");
        let kind = contents(&dir.join(&name));
        let remove = match kind {
            Contents::Home => {
                retained += 1;
                retained > keep.max(1)
            }
            Contents::Empty => installed.is_some_and(|next| id.checked_add(1) == Some(next)),
            Contents::Other => false,
        };
        installed = (kind == Contents::Home).then_some(id);
        if remove && !current.ends_with(&name) {
            doomed.push(id.to_string());
        }
    }
    Ok(doomed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn keeps_complete_generations_current_manual_and_unknown_profiles() {
        let dir = std::env::temp_dir().join(format!("profile-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for (id, entries) in [
            (1, "{}"),
            (2, r#"{"home-manager-path":{}}"#),
            (3, "{}"),
            (4, r#"{"manual":{}}"#),
            (5, "null"),
            (6, r#"{"home-manager-path":{}}"#),
            (7, "{}"),
            (8, r#"{"home-manager-path":{}}"#),
            (9, "{}"),
            (10, r#"{"home-manager-path":{}}"#),
        ] {
            let path = dir.join(id.to_string());
            fs::create_dir(&path).unwrap();
            fs::write(
                path.join("manifest.json"),
                format!(r#"{{"elements":{entries}}}"#),
            )
            .unwrap();
            symlink(path, dir.join(format!("profile-{id}-link"))).unwrap();
        }
        symlink("profile-2-link", dir.join("profile")).unwrap();
        assert_eq!(obsolete(&dir, 2).unwrap(), ["9", "7", "6", "1"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
