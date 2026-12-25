//! Work that runs outside the window's thread, so that slow disks and huge folders never freeze
//! the window.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use eayui_core::app::AppHandle;

use crate::agents::{Agent, Found};
use crate::app::Msg;
use crate::editor::file::{save, SaveError};
use crate::editor::syntax::Syntax;
use crate::editor::Document;
use crate::files::{self, Entry, IndexedFile, Match};
use crate::git::{self, Action, Branch, FileChange, Line, Status};

/// More places than this do not help anyone.
const MAX_FOUND: usize = 500;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Job {
    List {
        folder: PathBuf,
        ignored: bool,
    },
    /// With a folder of drafts, unsaved edits come back with the file.
    Read(PathBuf, Option<PathBuf>),
    Save {
        path: PathBuf,
        bytes: Vec<u8>,
        /// Names the file that should be on disk.
        known: Option<u64>,
    },
    /// Finds the colours of an open file.
    Parse(PathBuf, Unparsed),
    /// Looks for text in the folder.
    Search(PathBuf, String),
    Index(PathBuf),
    Trash(PathBuf),
    FindAgents,
    /// These start with the folder of the repository.
    Diff(PathBuf, FileChange),
    Branches(PathBuf),
    Git(PathBuf, Action),
}

/// A document gives out one of these at a time, so any two for the same file are the same job.
#[derive(Clone)]
pub struct Unparsed(pub Arc<(Syntax, Vec<String>)>);

impl PartialEq for Unparsed {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Unparsed {}

impl std::hash::Hash for Unparsed {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

pub enum Done {
    Status(Option<Status>),
    Diffed(FileChange, Result<Vec<Line>, String>),
    Branches(Result<Vec<Branch>, String>),
    Acted(Action, Result<(), String>),
    Parsed(PathBuf, Option<Syntax>),
    Listed(PathBuf, Result<Vec<Entry>, String>),
    Read(PathBuf, io::Result<Box<Document>>),
    Saved(PathBuf, Result<u64, SaveError>),
    /// The text that was looked for, and where it is.
    Found(String, Vec<Match>),
    Indexed(Vec<IndexedFile>),
    Trashed(PathBuf, Result<(), String>),
    Changed(HashSet<PathBuf>),
    FoundAgents(Found),
}

pub struct Jobs {
    results: Sender<(Option<Job>, Done)>,
    incoming: Receiver<(Option<Job>, Done)>,
    handle: Option<AppHandle>,
    /// Jobs that run now, and whether each has to run again after that. A job never runs twice
    /// at the same time, so an old result cannot replace a newer one.
    running: HashMap<Job, bool>,
    newest_search: Arc<AtomicU64>,
}

impl Jobs {
    pub fn new() -> Self {
        let (results, incoming) = channel();
        Self {
            results,
            incoming,
            handle: None,
            running: HashMap::new(),
            newest_search: Arc::default(),
        }
    }

    pub fn start(&mut self, handle: AppHandle) {
        self.handle = Some(handle);
    }

    pub fn run(&mut self, job: Job) {
        if let Some(again) = self.running.get_mut(&job) {
            *again = true;
            return;
        }
        self.running.insert(job.clone(), false);
        let report = self.reporter();
        // A newer search ends the ones before it.
        let newest = self.newest_search.clone();
        let turn = match job {
            Job::Search(..) => newest.fetch_add(1, Ordering::Relaxed) + 1,
            _ => 0,
        };
        std::thread::spawn(move || {
            let done = match &job {
                Job::List { folder, ignored } => Done::Listed(
                    folder.clone(),
                    files::list(folder, *ignored).map_err(|err| err.to_string()),
                ),
                Job::Read(path, drafts) => Done::Read(
                    path.clone(),
                    Document::open(path, drafts.as_deref()).map(Box::new),
                ),
                Job::Save { path, bytes, known } => {
                    Done::Saved(path.clone(), save(path, bytes, *known))
                }
                Job::Parse(path, unparsed) => {
                    let (syntax, lines) = &*unparsed.0;
                    Done::Parsed(path.clone(), syntax.parse_again(lines))
                }
                Job::Search(root, wanted) => {
                    let stop = || newest.load(Ordering::Relaxed) != turn;
                    let found = files::search_text(root, wanted, MAX_FOUND, stop);
                    Done::Found(wanted.clone(), found)
                }
                Job::Index(root) => Done::Indexed(files::index(root)),
                Job::Trash(path) => Done::Trashed(path.clone(), files::move_to_trash(path)),
                Job::FindAgents => Done::FoundAgents(Agent::find_all()),
                Job::Diff(top, entry) => Done::Diffed(entry.clone(), git::diff(top, entry)),
                Job::Branches(top) => Done::Branches(git::branches(top)),
                Job::Git(top, action) => {
                    let trash = |path: &Path| files::move_to_trash(path);
                    Done::Acted(action.clone(), git::act(top, action, trash))
                }
            };
            report(Some(job), done);
        });
    }

    fn reporter(&self) -> impl Fn(Option<Job>, Done) + Send + 'static {
        let (results, handle) = (self.results.clone(), self.handle.clone());
        move |job, done| {
            let _ = results.send((job, done));
            if let Some(handle) = &handle {
                handle.dispatch(Msg::Wake);
            }
        }
    }

    /// A callback for [`crate::watch::Watch`].
    pub fn change_reporter(&self) -> impl Fn(HashSet<PathBuf>) + Send + 'static {
        let report = self.reporter();
        move |paths| report(None, Done::Changed(paths))
    }

    /// A callback for [`GitWatch`](crate::git::GitWatch).
    pub fn status_reporter(&self) -> impl Fn(Option<Status>) + Send + 'static {
        let report = self.reporter();
        move |status| report(None, Done::Status(status))
    }

    pub fn next_result(&mut self) -> Option<Done> {
        let (job, done) = self.incoming.try_recv().ok()?;
        if let Some(job) = job {
            if self.running.remove(&job) == Some(true)
                && !matches!(job, Job::Trash(_) | Job::Save { .. } | Job::Git(..))
            {
                self.run(job);
            }
        }
        Some(done)
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.running.is_empty()
    }
}

/// Opens another window of eay-code for `folder`.
pub fn open_window(folder: &Path) -> std::io::Result<()> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg(folder).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    // Collects the exit code, so that no zombie process stays behind on Linux and macOS.
    std::thread::spawn(move || child.wait());
    Ok(())
}
