//! What the desktop app remembers between runs: the recent folders, how each window looked, and
//! the theme. One JSON file holds it all.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::agents::Agent;

const MAX_FOLDERS: usize = 30;
/// Changes that follow each other within this time are written once.
const QUIET: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelState {
    pub open: bool,
    pub size: f32,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            open: true,
            size: 260.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderState {
    pub path: PathBuf,
    pub window: (f32, f32),
    pub files: PanelState,
    pub agents: PanelState,
    pub terminal: PanelState,
    pub tabs: Vec<PathBuf>,
    pub active_tab: usize,
    pub open_folders: Vec<PathBuf>,
}

impl Default for FolderState {
    fn default() -> Self {
        let panel = |size| PanelState { open: true, size };
        Self {
            path: PathBuf::new(),
            window: (1280.0, 800.0),
            files: panel(260.0),
            agents: panel(340.0),
            terminal: panel(220.0),
            tabs: Vec::new(),
            active_tab: 0,
            open_folders: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub theme: ThemeChoice,
    /// The agent that starts first.
    pub agent: Agent,
    /// The last used folder comes first.
    pub folders: Vec<FolderState>,
}

impl Saved {
    /// A missing or broken file counts as empty: it only holds conveniences.
    pub fn load(file: &Path) -> Self {
        fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn folder(&self, path: &Path) -> FolderState {
        self.folders
            .iter()
            .find(|folder| folder.path == path)
            .cloned()
            .unwrap_or_else(|| FolderState {
                path: path.to_path_buf(),
                ..FolderState::default()
            })
    }

    fn write(&self, file: &Path) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        // Written next to the old file and then swapped, so a crash cannot leave half a file.
        let draft = file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&draft, serde_json::to_string_pretty(self)?)?;
        fs::rename(&draft, file)
    }
}

pub fn default_file() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("eay-code").join("desktop.json"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub folder: FolderState,
    /// Set once the user picks a theme in this window, so that an older window does not undo
    /// the choice of a newer one.
    pub theme: Option<ThemeChoice>,
    /// The same for the default agent.
    pub agent: Option<Agent>,
}

/// Writes changes in the background. Dropping it writes what is left.
pub struct Saver {
    changes: Option<Sender<Change>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    pub fn new(file: PathBuf) -> Self {
        let (changes, incoming) = channel::<Change>();
        let thread = std::thread::spawn(move || {
            while let Ok(mut latest) = incoming.recv() {
                let ended = loop {
                    match incoming.recv_timeout(QUIET) {
                        Ok(newer) => latest = newer,
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    }
                };
                apply(&file, latest);
                if ended {
                    break;
                }
            }
        });
        Self {
            changes: Some(changes),
            thread: Some(thread),
        }
    }

    pub fn save(&self, change: Change) {
        if let Some(changes) = &self.changes {
            let _ = changes.send(change);
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.changes = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Reads the file again before writing, because another window may have changed it.
fn apply(file: &Path, change: Change) {
    let mut saved = Saved::load(file);
    saved.folders.retain(|f| f.path != change.folder.path);
    saved.folders.insert(0, change.folder);
    saved.folders.truncate(MAX_FOLDERS);
    if let Some(theme) = change.theme {
        saved.theme = theme;
    }
    if let Some(agent) = change.agent {
        saved.agent = agent;
    }
    if let Err(err) = saved.write(file) {
        eprintln!("eay-code: cannot save {}: {err}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, theme: Option<ThemeChoice>) -> Change {
        Change {
            folder: FolderState {
                path: path.into(),
                ..FolderState::default()
            },
            theme,
            agent: None,
        }
    }

    #[test]
    fn keeps_each_folder_and_puts_the_last_one_first() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deep/desktop.json");
        apply(&file, change("/a", Some(ThemeChoice::Light)));
        apply(&file, change("/b", None));
        let mut again = change("/a", None);
        again.folder.files.size = 300.0;
        apply(&file, again);

        let saved = Saved::load(&file);
        let paths: Vec<_> = saved.folders.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(saved.folder(Path::new("/a")).files.size, 300.0);
        assert_eq!(saved.theme, ThemeChoice::Light);
        assert_eq!(saved.folder(Path::new("/new")).path, Path::new("/new"));
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn dropping_the_saver_writes_the_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desktop.json");
        let saver = Saver::new(file.clone());
        saver.save(change("/a", None));
        saver.save(change("/b", None));
        drop(saver);
        // Only the last of two quick changes is written.
        assert_eq!(Saved::load(&file).folders.len(), 1);
        assert_eq!(Saved::load(&file).folders[0].path, Path::new("/b"));
    }

    #[test]
    fn a_broken_file_counts_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desktop.json");
        fs::write(&file, "{ not json").unwrap();
        assert_eq!(Saved::load(&file), Saved::default());
    }
}
