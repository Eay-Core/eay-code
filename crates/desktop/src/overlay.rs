//! What can cover the window: the palette and the small dialogs.

use std::path::PathBuf;

use crate::commands::{self, Command};
use crate::files::{search, IndexedFile, Match};
use crate::git::{Branch, FileChange};
use crate::view::name_of;

/// More matches than this do not help anyone.
const MAX_FILES: usize = 100;

#[derive(Debug)]
pub enum Overlay {
    None,
    Palette(Palette),
    Dialog(Dialog),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteKind {
    Files,
    Commands,
    Recent,
    /// Text in the files of the folder.
    Search,
    /// Branches of the repository.
    Branches,
    /// What can be done with the selected file, which has this name.
    FileActions(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Path below the open folder, with `/` between the parts.
    File(String),
    Command(Command),
    Folder(PathBuf),
    Branch(Branch),
    /// A file, a line, and the first and last byte in it.
    Place(String, usize, (usize, usize)),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub label: String,
    /// Folder of a file, or shortcut of a command.
    pub detail: String,
    pub pick: Pick,
}

#[derive(Debug)]
pub struct Palette {
    pub kind: PaletteKind,
    pub query: String,
    pub items: Vec<Item>,
    pub selected: usize,
    /// All of them, for the palette that lists branches.
    pub branches: Vec<Branch>,
}

impl Palette {
    pub fn new(kind: PaletteKind) -> Self {
        Self {
            kind,
            query: String::new(),
            items: Vec::new(),
            selected: 0,
            branches: Vec::new(),
        }
    }

    pub fn title(&self) -> &str {
        match &self.kind {
            PaletteKind::Files => "Go to file",
            PaletteKind::Commands => "Commands",
            PaletteKind::Recent => "Recent folders",
            PaletteKind::Search => "Search in folder",
            PaletteKind::Branches => "Switch branch",
            PaletteKind::FileActions(name) => name,
        }
    }

    pub fn fill(&mut self, files: &[IndexedFile], recent: &[PathBuf]) {
        let query = self.query.trim().to_lowercase();
        let command = |command: &Command, label: &str| Item {
            label: label.to_string(),
            detail: commands::shortcut(*command).unwrap_or_default(),
            pick: Pick::Command(*command),
        };
        self.items = match &self.kind {
            PaletteKind::Files => search(files, &self.query, MAX_FILES)
                .into_iter()
                .map(|file| {
                    let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                    Item {
                        label: name.to_string(),
                        detail: folder.to_string(),
                        pick: Pick::File(file.path.clone()),
                    }
                })
                .collect(),
            PaletteKind::Commands => commands::ALL
                .iter()
                .filter(|(c, label, _)| {
                    *c != Command::Palette && label.to_lowercase().contains(&query)
                })
                .map(|(c, label, _)| command(c, label))
                .collect(),
            PaletteKind::FileActions(_) => commands::ALL
                .iter()
                .filter(|(c, label, _)| {
                    let about_files = matches!(
                        c,
                        Command::NewFile | Command::NewFolder | Command::Rename | Command::Delete
                    );
                    about_files && label.to_lowercase().contains(&query)
                })
                .map(|(c, label, _)| command(c, label))
                .collect(),
            // Comes from the background, see `show_found`.
            PaletteKind::Search => return,
            PaletteKind::Branches => self
                .branches
                .iter()
                .filter(|branch| branch.name.to_lowercase().contains(&query))
                .map(|branch| Item {
                    label: branch.name.clone(),
                    detail: if branch.remote { "on the server" } else { "" }.to_string(),
                    pick: Pick::Branch(branch.clone()),
                })
                .collect(),
            PaletteKind::Recent => recent
                .iter()
                .filter(|path| path.to_string_lossy().to_lowercase().contains(&query))
                .map(|path| Item {
                    label: name_of(path),
                    detail: path.display().to_string(),
                    pick: Pick::Folder(path.clone()),
                })
                .collect(),
        };
        self.selected = 0;
    }

    pub fn show_found(&mut self, found: Vec<Match>) {
        let items = found.into_iter().map(|m| Item {
            label: m.text,
            detail: format!("{}:{}", m.path, m.line + 1),
            pick: Pick::Place(m.path, m.line, m.bytes),
        });
        self.items = items.collect();
        self.selected = 0;
    }

    /// Moves the selection and wraps around at the ends.
    pub fn move_by(&mut self, step: isize) {
        let count = self.items.len() as isize;
        if count > 0 {
            self.selected = (self.selected as isize + step).rem_euclid(count) as usize;
        }
    }
}

#[derive(Debug)]
pub enum Dialog {
    New {
        folder: PathBuf,
        is_folder: bool,
        name: String,
        problem: Option<String>,
    },
    Rename {
        path: PathBuf,
        name: String,
        problem: Option<String>,
    },
    Delete {
        path: PathBuf,
        is_folder: bool,
    },
    /// Closing a tab with unsaved edits.
    Unsaved {
        path: PathBuf,
    },
    /// Undoing changes that are in no commit.
    Discard(Vec<FileChange>),
}

impl Dialog {
    pub fn new_entry(folder: PathBuf, is_folder: bool) -> Self {
        Self::New {
            folder,
            is_folder,
            name: String::new(),
            problem: None,
        }
    }

    pub fn rename(path: PathBuf) -> Self {
        Self::Rename {
            name: name_of(&path),
            path,
            problem: None,
        }
    }

    pub fn delete(path: PathBuf, is_folder: bool) -> Self {
        Self::Delete { path, is_folder }
    }

    pub fn has_name(&self) -> bool {
        !matches!(
            self,
            Self::Delete { .. } | Self::Unsaved { .. } | Self::Discard(_)
        )
    }

    pub fn set_name(&mut self, text: &str) {
        if let Self::New { name, problem, .. } | Self::Rename { name, problem, .. } = self {
            *name = text.to_string();
            *problem = None;
        }
    }

    pub fn set_problem(&mut self, text: String) {
        if let Self::New { problem, .. } | Self::Rename { problem, .. } = self {
            *problem = Some(text);
        }
    }
}
