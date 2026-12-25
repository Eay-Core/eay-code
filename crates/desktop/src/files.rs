//! Everything that touches the user's files: listing, reading, searching and changing them.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

/// Files above this size are not shown.
const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;
/// Quick open stops looking after this many files.
const MAX_INDEXED: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// Left out of git by an ignore file.
    pub ignored: bool,
}

/// Lists `dir`: folders first, then by name. `ignored` says that `dir` itself is ignored, which
/// makes everything in it ignored.
pub fn list(dir: &Path, ignored: bool) -> io::Result<Vec<Entry>> {
    let kept: HashSet<OsString> = if ignored {
        HashSet::new()
    } else {
        walker(dir)
            .max_depth(Some(1))
            .build()
            .flatten()
            .map(|entry| entry.file_name().to_owned())
            .collect()
    };
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        // `metadata` follows links, so a link to a folder opens like a folder.
        let is_dir = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
            Ok(kind) => kind.is_dir(),
            Err(_) => false,
        };
        entries.push(Entry {
            is_dir,
            ignored: !kept.contains(&name),
            name: name.to_string_lossy().into_owned(),
        });
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

/// Walks files the way git sees them, including dotfiles but not `.git`.
fn walker(dir: &Path) -> WalkBuilder {
    let mut builder = WalkBuilder::new(dir);
    builder
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != ".git");
    builder
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    /// Path below the open folder, with `/` between the parts.
    pub path: String,
    lower: String,
}

impl IndexedFile {
    pub fn new(path: String) -> Self {
        let lower = path.to_lowercase();
        Self { path, lower }
    }
}

/// Every file below `root` that git does not ignore.
pub fn index(root: &Path) -> Vec<IndexedFile> {
    walker(root)
        .build()
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|kind| !kind.is_dir()))
        .filter_map(|entry| {
            let relative = entry.path().strip_prefix(root).ok()?;
            let parts: Vec<_> = relative.iter().map(|part| part.to_string_lossy()).collect();
            Some(IndexedFile::new(parts.join("/")))
        })
        .take(MAX_INDEXED)
        .collect()
}

/// The best `limit` matches for `query`: names that start with it, names that contain it, paths
/// that contain it, then paths that contain its letters in order.
pub fn search<'a>(files: &'a [IndexedFile], query: &str, limit: usize) -> Vec<&'a IndexedFile> {
    let query: String = query
        .to_lowercase()
        .replace('\\', "/")
        .split_whitespace()
        .collect();
    let mut found: Vec<_> = files
        .iter()
        .filter_map(|file| {
            Some((
                rank(&file.lower, &query)?,
                file.path.len(),
                &file.path,
                file,
            ))
        })
        .collect();
    found.sort_unstable_by_key(|&(rank, len, path, _)| (rank, len, path));
    found.truncate(limit);
    found.into_iter().map(|(.., file)| file).collect()
}

fn rank(path: &str, query: &str) -> Option<u8> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.starts_with(query) {
        Some(0)
    } else if name.contains(query) {
        Some(1)
    } else if path.contains(query) {
        Some(2)
    } else {
        let mut letters = path.chars();
        query
            .chars()
            .all(|wanted| letters.any(|letter| letter == wanted))
            .then_some(3)
    }
}

/// The lines of a text file, or why it cannot be shown.
pub fn read_lines(path: &Path) -> Result<Vec<String>, String> {
    let size = fs::metadata(path).map_err(|err| err.to_string())?.len();
    if size > MAX_TEXT_BYTES {
        return Err("This file is too large to show.".into());
    }
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    if bytes.contains(&0) {
        return Err("This is a binary file.".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "This file is not UTF-8 text.".to_string())?;
    Ok(text
        .lines()
        .map(|line| line.replace('\t', "    "))
        .collect())
}

/// Checks a name that the user typed for a new or renamed file.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        Err("Enter a name.")
    } else if name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        Err("A name cannot be a path.")
    } else if cfg!(windows)
        && (name.contains(['<', '>', ':', '"', '|', '?', '*']) || name.ends_with(['.', ' ']))
    {
        Err("Windows does not allow this name.")
    } else {
        Ok(())
    }
}

pub fn create_file(path: &Path) -> io::Result<()> {
    fs::File::create_new(path).map(drop)
}

pub fn create_folder(path: &Path) -> io::Result<()> {
    fs::create_dir(path)
}

/// Renames without ever replacing another file.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() && !same_file(from, to) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file with this name already exists",
        ));
    }
    fs::rename(from, to)
}

/// True when only the case of the name differs on a disk that ignores case.
fn same_file(a: &Path, b: &Path) -> bool {
    let lower = |path: &Path| path.to_string_lossy().to_lowercase();
    lower(a) == lower(b)
        && matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Moves a file or folder to the system trash. Never deletes it for good.
#[cfg(not(test))]
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|err| err.to_string())
}

/// Tests work in temporary folders and must not fill the user's trash.
#[cfg(test)]
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    let gone = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    gone.map_err(|err| err.to_string())
}

/// `path` after `from` was renamed to `to`, when it was that file or inside that folder.
pub fn renamed(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(entries: &[Entry]) -> Vec<(&str, bool)> {
        entries
            .iter()
            .map(|e| (e.name.as_str(), e.ignored))
            .collect()
    }

    #[test]
    fn lists_folders_first_and_marks_ignored_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::write(root.join("b.rs"), "").unwrap();
        fs::write(root.join("A.log"), "").unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/x.log"), "").unwrap();

        assert_eq!(
            names(&list(root, false).unwrap()),
            [
                ("src", false),
                ("target", true),
                (".gitignore", false),
                ("A.log", true),
                ("b.rs", false)
            ]
        );
        assert_eq!(
            names(&list(&root.join("target"), true).unwrap()),
            [("debug", true)]
        );
        // The ignore file of a parent folder counts too.
        assert_eq!(
            names(&list(&root.join("src"), false).unwrap()),
            [("x.log", true)]
        );
    }

    #[test]
    fn index_leaves_out_ignored_files_and_git() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "").unwrap();
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        fs::write(root.join("x.log"), "").unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        let mut found: Vec<_> = index(root).into_iter().map(|f| f.path).collect();
        found.sort();
        assert_eq!(found, [".gitignore", "src/main.rs"]);
    }

    #[test]
    fn search_puts_name_matches_first() {
        let files: Vec<_> = [
            "main/readme.md",
            "src/domain.rs",
            "src/main.rs",
            "m/a/i/n.txt",
        ]
        .map(|p| IndexedFile::new(p.into()))
        .into();
        let paths = |query| -> Vec<_> {
            search(&files, query, 10)
                .iter()
                .map(|f| f.path.as_str())
                .collect()
        };
        assert_eq!(
            paths("main"),
            [
                "src/main.rs",
                "src/domain.rs",
                "main/readme.md",
                "m/a/i/n.txt"
            ]
        );
        assert_eq!(paths("SRC\\main"), ["src/main.rs", "src/domain.rs"]);
        assert_eq!(paths("zzz"), Vec::<&str>::new());
        assert_eq!(search(&files, "", 2).len(), 2);
    }

    #[test]
    fn rename_never_replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::write(path("a"), "a").unwrap();
        fs::write(path("b"), "b").unwrap();
        assert!(rename(&path("a"), &path("b")).is_err());
        assert_eq!(fs::read_to_string(path("b")).unwrap(), "b");
        rename(&path("a"), &path("A")).unwrap();
        rename(&path("A"), &path("c")).unwrap();
        assert_eq!(fs::read_to_string(path("c")).unwrap(), "a");
        assert!(create_file(&path("c")).is_err());
    }

    /// Leaves a small file in the trash of the user, so it only runs on request:
    /// `cargo test --workspace -- --ignored system_trash`
    #[test]
    #[ignore]
    fn system_trash_takes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("eay-code trash test.txt");
        fs::write(&path, "").unwrap();
        trash::delete(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn refuses_names_that_are_paths() {
        for name in ["", " ", ".", "..", "a/b", "a\\b"] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
        assert!(check_name(".env").is_ok());
        assert!(check_name("my file.txt").is_ok());
    }

    #[test]
    fn explains_files_it_cannot_show() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        fs::write(&path, "one\r\n\ttwo\n").unwrap();
        assert_eq!(read_lines(&path).unwrap(), ["one", "    two"]);
        fs::write(&path, [0, 1, 2]).unwrap();
        assert!(read_lines(&path).unwrap_err().contains("binary"));
        fs::write(&path, vec![b'a'; MAX_TEXT_BYTES as usize + 1]).unwrap();
        assert!(read_lines(&path).unwrap_err().contains("too large"));
    }

    #[test]
    fn renamed_follows_files_inside_a_folder() {
        let (from, to) = (Path::new("/w/a"), Path::new("/w/b"));
        assert_eq!(
            renamed(Path::new("/w/a/x.rs"), from, to),
            Some("/w/b/x.rs".into())
        );
        assert_eq!(renamed(from, from, to), Some("/w/b".into()));
        assert_eq!(renamed(Path::new("/w/ab"), from, to), None);
    }
}
