//! Work that runs outside the window's thread, so that slow disks and huge folders never freeze
//! the window.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use eayui_core::app::AppHandle;

use crate::agents::{Agent, Found};
use crate::app::Msg;
use crate::files::{self, Entry, IndexedFile};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Job {
    List { folder: PathBuf, ignored: bool },
    Read(PathBuf),
    Index(PathBuf),
    Trash(PathBuf),
    FindAgents,
}

#[derive(Debug)]
pub enum Done {
    Listed(PathBuf, Result<Vec<Entry>, String>),
    Read(PathBuf, Result<Vec<String>, String>),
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
}

impl Jobs {
    pub fn new() -> Self {
        let (results, incoming) = channel();
        Self {
            results,
            incoming,
            handle: None,
            running: HashMap::new(),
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
        std::thread::spawn(move || {
            let done = match &job {
                Job::List { folder, ignored } => Done::Listed(
                    folder.clone(),
                    files::list(folder, *ignored).map_err(|err| err.to_string()),
                ),
                Job::Read(path) => Done::Read(path.clone(), files::read_lines(path)),
                Job::Index(root) => Done::Indexed(files::index(root)),
                Job::Trash(path) => Done::Trashed(path.clone(), files::move_to_trash(path)),
                Job::FindAgents => Done::FoundAgents(Agent::find_all()),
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

    pub fn next_result(&mut self) -> Option<Done> {
        let (job, done) = self.incoming.try_recv().ok()?;
        if let Some(job) = job {
            if self.running.remove(&job) == Some(true) && !matches!(job, Job::Trash(_)) {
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
