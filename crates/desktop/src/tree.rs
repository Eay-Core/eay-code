//! The file tree without its looks: which folders are open, and the rows that follow from it.
//! It never reads the disk. The app lists folders in the background and passes them in.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::files::{renamed, Entry};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Listing {
    Loading,
    Ready(Vec<Entry>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    File,
    Folder {
        open: bool,
    },
    /// Text in place of a folder's content, such as "Loading…". Cannot be selected.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub kind: RowKind,
    pub ignored: bool,
}

/// What the app has to do after a key press in the tree.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    OpenFile(PathBuf),
    /// List these folders.
    List(PathBuf),
}

#[derive(Debug)]
pub struct FileTree {
    root: PathBuf,
    folders: HashMap<PathBuf, Listing>,
    open: BTreeSet<PathBuf>,
    rows: Vec<Row>,
    selected: Option<PathBuf>,
}

impl FileTree {
    /// A tree in which `open` folders are open. List [`Self::root`] and those folders next.
    pub fn new(root: PathBuf, open: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut tree = Self {
            open: open.into_iter().filter(|p| p.starts_with(&root)).collect(),
            folders: HashMap::new(),
            rows: Vec::new(),
            selected: None,
            root,
        };
        tree.folders.insert(tree.root.clone(), Listing::Loading);
        for folder in tree.open.clone() {
            tree.folders.insert(folder, Listing::Loading);
        }
        tree.rebuild();
        tree
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The folders that are open or were open before, so their content is known.
    pub fn listed(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders.keys()
    }

    pub fn is_listed(&self, folder: &Path) -> bool {
        self.folders.contains_key(folder)
    }

    pub fn open_folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.open.iter()
    }

    pub fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_deref()?;
        self.rows
            .iter()
            .position(|row| row.path == selected && row.kind != RowKind::Note)
    }

    pub fn select(&mut self, path: &Path) {
        self.selected = Some(path.to_path_buf());
    }

    pub fn is_folder(&self, path: &Path) -> bool {
        path == self.root || self.entry(path).is_some_and(|entry| entry.is_dir)
    }

    /// Whether git ignores `path`.
    pub fn is_ignored(&self, path: &Path) -> bool {
        self.entry(path).is_some_and(|entry| entry.ignored)
    }

    fn entry(&self, path: &Path) -> Option<&Entry> {
        let name = path.file_name()?.to_string_lossy();
        match self.folders.get(path.parent()?)? {
            Listing::Ready(entries) => entries.iter().find(|entry| entry.name == name),
            _ => None,
        }
    }

    /// The folder in which a new file belongs: the selected folder, or the one around the
    /// selected file.
    pub fn target_folder(&self) -> PathBuf {
        match self.selected() {
            Some(path) if self.is_folder(path) => path.to_path_buf(),
            Some(path) => path.parent().unwrap_or(&self.root).to_path_buf(),
            None => self.root.clone(),
        }
    }

    /// Takes in the content of `folder`. Folders that are gone are forgotten.
    pub fn set_listing(&mut self, folder: &Path, result: Result<Vec<Entry>, String>) {
        let listing = match result {
            Ok(entries) => {
                let gone: Vec<PathBuf> = self
                    .folders
                    .keys()
                    .chain(&self.open)
                    .filter(|known| known.parent() == Some(folder))
                    .filter(|known| {
                        let name = known.file_name().unwrap_or_default().to_string_lossy();
                        !entries.iter().any(|e| e.is_dir && e.name == name)
                    })
                    .cloned()
                    .collect();
                for path in gone {
                    self.forget(&path);
                }
                Listing::Ready(entries)
            }
            Err(error) => Listing::Failed(error),
        };
        self.folders.insert(folder.to_path_buf(), listing);
        self.rebuild();
    }

    fn forget(&mut self, folder: &Path) {
        self.folders.retain(|path, _| !path.starts_with(folder));
        self.open.retain(|path| !path.starts_with(folder));
    }

    /// Opens `folder`. Returns whether it has to be listed first.
    pub fn open(&mut self, folder: &Path) -> bool {
        if folder == self.root {
            return false;
        }
        self.open.insert(folder.to_path_buf());
        let unknown = !matches!(self.folders.get(folder), Some(Listing::Ready(_)));
        if unknown {
            self.folders.insert(folder.to_path_buf(), Listing::Loading);
        }
        self.rebuild();
        unknown
    }

    pub fn close(&mut self, folder: &Path) {
        self.open.remove(folder);
        self.rebuild();
    }

    /// Opens a closed folder, closes an open one, opens a file.
    pub fn activate(&mut self, path: &Path) -> Outcome {
        self.select(path);
        if !self.is_folder(path) {
            Outcome::OpenFile(path.to_path_buf())
        } else if self.open.contains(path) {
            self.close(path);
            Outcome::Nothing
        } else {
            self.open_and_list(path)
        }
    }

    fn open_and_list(&mut self, path: &Path) -> Outcome {
        if self.open(path) {
            Outcome::List(path.to_path_buf())
        } else {
            Outcome::Nothing
        }
    }

    /// Opens every folder above `path` and selects it. Returns the folders to list.
    pub fn reveal(&mut self, path: &Path) -> Vec<PathBuf> {
        let above: Vec<PathBuf> = path
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(&self.root) && *p != self.root)
            .map(Path::to_path_buf)
            .collect();
        self.select(path);
        above.into_iter().filter(|p| self.open(p)).collect()
    }

    /// Keeps folders open when they, or a folder above them, get a new name.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        let new = |path: &Path| renamed(path, from, to).unwrap_or_else(|| path.to_path_buf());
        self.open = self.open.iter().map(|path| new(path)).collect();
        self.folders = std::mem::take(&mut self.folders)
            .into_iter()
            .map(|(path, listing)| (new(&path), listing))
            .collect();
        self.selected = self.selected.as_deref().map(new);
    }

    /// Moves the selection by `step` rows and stops at the ends. Starts above the first row.
    pub fn move_by(&mut self, step: isize) {
        let from = self.selected_index();
        let mut at = match from {
            Some(index) => index as isize + step,
            None => step - 1,
        };
        at = at.clamp(0, self.rows.len().saturating_sub(1) as isize);
        // Step over notes; at an end, look back the other way.
        let forward = if step < 0 { -1 } else { 1 };
        for direction in [forward, -forward] {
            let mut index = at;
            while let Some(row) = usize::try_from(index).ok().and_then(|i| self.rows.get(i)) {
                if row.kind != RowKind::Note {
                    self.selected = Some(row.path.clone());
                    return;
                }
                index += direction;
            }
        }
    }

    /// Right arrow: opens a folder, or moves into an open one.
    pub fn step_in(&mut self) -> Outcome {
        let Some(row) = self.selected_index().map(|i| self.rows[i].clone()) else {
            self.move_by(0);
            return Outcome::Nothing;
        };
        match row.kind {
            RowKind::Folder { open: false } => self.open_and_list(&row.path),
            RowKind::Folder { open: true } => {
                self.move_by(1);
                Outcome::Nothing
            }
            _ => Outcome::Nothing,
        }
    }

    /// Left arrow: closes an open folder, or moves to the folder around the row.
    pub fn step_out(&mut self) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let row = &self.rows[index];
        let path = row.path.clone();
        if row.kind == (RowKind::Folder { open: true }) {
            self.close(&path);
        } else if let Some(parent) = path.parent().filter(|p| *p != self.root) {
            self.selected = Some(parent.to_path_buf());
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::with_capacity(self.rows.len());
        self.add_rows(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn add_rows(&self, folder: &Path, depth: usize, rows: &mut Vec<Row>) {
        let note = |name: &str| Row {
            path: folder.to_path_buf(),
            name: name.to_string(),
            depth,
            kind: RowKind::Note,
            ignored: false,
        };
        match self.folders.get(folder) {
            None | Some(Listing::Loading) => rows.push(note("Loading…")),
            Some(Listing::Failed(error)) => rows.push(note(error)),
            Some(Listing::Ready(entries)) if entries.is_empty() => rows.push(note("Empty")),
            Some(Listing::Ready(entries)) => {
                for entry in entries {
                    let path = folder.join(&entry.name);
                    let open = entry.is_dir && self.open.contains(&path);
                    rows.push(Row {
                        path: path.clone(),
                        name: entry.name.clone(),
                        depth,
                        kind: if entry.is_dir {
                            RowKind::Folder { open }
                        } else {
                            RowKind::File
                        },
                        ignored: entry.ignored,
                    });
                    if open {
                        self.add_rows(&path, depth + 1, rows);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.into(),
            is_dir,
            ignored: false,
        }
    }

    fn sample() -> FileTree {
        let mut tree = FileTree::new("/w".into(), []);
        tree.set_listing(
            Path::new("/w"),
            Ok(vec![entry("src", true), entry("a.txt", false)]),
        );
        tree
    }

    fn names(tree: &FileTree) -> Vec<&str> {
        tree.rows().iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn opens_and_closes_folders() {
        let mut tree = sample();
        let src = Path::new("/w/src");
        assert_eq!(tree.activate(src), Outcome::List(src.into()));
        assert_eq!(names(&tree), ["src", "Loading…", "a.txt"]);
        tree.set_listing(src, Ok(vec![entry("main.rs", false)]));
        assert_eq!(names(&tree), ["src", "main.rs", "a.txt"]);
        assert_eq!(tree.activate(src), Outcome::Nothing);
        assert_eq!(names(&tree), ["src", "a.txt"]);
        // Its content is still known, so it opens at once.
        assert_eq!(tree.activate(src), Outcome::Nothing);
        assert_eq!(names(&tree), ["src", "main.rs", "a.txt"]);
    }

    #[test]
    fn arrow_keys_walk_the_tree() {
        let mut tree = sample();
        tree.move_by(1);
        assert_eq!(tree.selected(), Some(Path::new("/w/src")));
        assert_eq!(tree.step_in(), Outcome::List("/w/src".into()));
        // "Loading…" cannot be selected.
        tree.move_by(1);
        assert_eq!(tree.selected(), Some(Path::new("/w/a.txt")));
        tree.set_listing(Path::new("/w/src"), Ok(vec![entry("main.rs", false)]));
        tree.move_by(-1);
        assert_eq!(tree.selected(), Some(Path::new("/w/src/main.rs")));
        tree.step_out();
        assert_eq!(tree.selected(), Some(Path::new("/w/src")));
        tree.step_out();
        assert_eq!(names(&tree), ["src", "a.txt"]);
        tree.move_by(isize::MAX / 2);
        assert_eq!(tree.selected(), Some(Path::new("/w/a.txt")));
    }

    #[test]
    fn a_folder_that_is_gone_is_forgotten() {
        let mut tree = sample();
        tree.open(Path::new("/w/src"));
        tree.set_listing(Path::new("/w/src"), Ok(vec![entry("x", true)]));
        tree.open(Path::new("/w/src/x"));
        tree.set_listing(Path::new("/w"), Ok(vec![entry("a.txt", false)]));
        assert_eq!(tree.open_folders().count(), 0);
        assert_eq!(tree.listed().count(), 1);
    }

    #[test]
    fn a_renamed_folder_stays_open() {
        let mut tree = sample();
        tree.open(Path::new("/w/src"));
        tree.set_listing(Path::new("/w/src"), Ok(vec![entry("main.rs", false)]));
        tree.select(Path::new("/w/src/main.rs"));
        tree.rename(Path::new("/w/src"), Path::new("/w/lib"));
        tree.set_listing(
            Path::new("/w"),
            Ok(vec![entry("lib", true), entry("a.txt", false)]),
        );
        assert_eq!(names(&tree), ["lib", "main.rs", "a.txt"]);
        assert_eq!(tree.selected(), Some(Path::new("/w/lib/main.rs")));
    }

    #[test]
    fn reveal_opens_the_folders_above() {
        let mut tree = sample();
        let mut to_list = tree.reveal(Path::new("/w/src/a/b.rs"));
        to_list.sort();
        assert_eq!(
            to_list,
            [PathBuf::from("/w/src"), PathBuf::from("/w/src/a")]
        );
        assert_eq!(tree.selected(), Some(Path::new("/w/src/a/b.rs")));
    }

    #[test]
    fn new_files_go_next_to_the_selected_file() {
        let mut tree = sample();
        assert_eq!(tree.target_folder(), Path::new("/w"));
        tree.select(Path::new("/w/src"));
        assert_eq!(tree.target_folder(), Path::new("/w/src"));
        tree.select(Path::new("/w/a.txt"));
        assert_eq!(tree.target_folder(), Path::new("/w"));
    }
}
