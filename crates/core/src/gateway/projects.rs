use std::path::Path;

use crate::gateway::types::ProjectItem;

/// Match `cwd` against registered gateway projects.
/// Prefers exact canonical path match, then deepest ancestor project root.
pub fn match_project_for_cwd(cwd: &Path, projects: &[ProjectItem]) -> Option<ProjectItem> {
    let canonical_cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let mut best: Option<(usize, ProjectItem)> = None;

    for project in projects {
        let Some(root_str) = &project.root else {
            continue;
        };
        if root_str.trim().is_empty() {
            continue;
        }
        let root_path = Path::new(root_str);
        let canonical_root =
            std::fs::canonicalize(root_path).unwrap_or_else(|_| root_path.to_path_buf());
        if canonical_cwd == canonical_root || canonical_cwd.starts_with(&canonical_root) {
            let depth = canonical_root.components().count();
            let replace = match &best {
                None => true,
                Some((best_depth, _)) => depth > *best_depth,
            };
            if replace {
                best = Some((depth, project.clone()));
            }
        }
    }

    best.map(|(_, project)| project)
}

/// Best-effort read of the current git branch for display in the TUI header.
pub fn detect_git_branch(cwd: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if branch.is_empty() {
        None
    } else {
        Some(branch)
    }
}

/// Capture `git diff` (staged + unstaged) for the `/diff` viewer.
pub fn capture_git_diff(cwd: &Path) -> String {
    let unstaged = std::process::Command::new("git")
        .args(["diff", "--no-color"])
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    let staged = std::process::Command::new("git")
        .args(["diff", "--cached", "--no-color"])
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    match (staged.trim().is_empty(), unstaged.trim().is_empty()) {
        (true, true) => "No uncommitted changes in this repository.".to_string(),
        (false, true) => format!("# Staged Changes\n{staged}"),
        (true, false) => unstaged,
        (false, false) => format!("# Staged Changes\n{staged}\n# Unstaged Changes\n{unstaged}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_deepest_matching_project_root() {
        let projects = vec![
            ProjectItem {
                id: "prj_parent".into(),
                name: "parent".into(),
                root: Some("/tmp/repo".into()),
                instructions: None,
            },
            ProjectItem {
                id: "prj_child".into(),
                name: "child".into(),
                root: Some("/tmp/repo/apps/web".into()),
                instructions: None,
            },
        ];
        let matched = match_project_for_cwd(Path::new("/tmp/repo/apps/web/src"), &projects);
        assert_eq!(matched.map(|p| p.id), Some("prj_child".to_string()));
    }
}
