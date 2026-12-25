//! Tells the app when files change on disk.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// Changes are reported together once it is quiet for this long.
const QUIET: Duration = Duration::from_millis(100);
/// During a long stream of changes, such as a build, they are reported this often.
const LONGEST_WAIT: Duration = Duration::from_millis(500);

/// Linux needs one watch per folder, and has a limit on them. There only the folders of
/// interest are watched. Windows and macOS watch the whole tree at no extra cost. On Windows a
/// watch per folder would also stop the folders above it from being renamed.
const PER_FOLDER: bool = cfg!(not(any(windows, target_os = "macos")));

pub struct Watch {
    watcher: RecommendedWatcher,
    folders: Arc<Mutex<HashSet<PathBuf>>>,
}

impl Watch {
    /// Calls `on_change` from another thread with the changed paths. Only paths directly inside
    /// the folders given to [`Self::set_folders`] are reported; `root` itself means that
    /// anything may have changed.
    pub fn new(
        root: &Path,
        on_change: impl Fn(HashSet<PathBuf>) + Send + 'static,
    ) -> notify::Result<Self> {
        let folders = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
        let (paths, incoming) = channel::<PathBuf>();
        let of_interest = folders.clone();
        let everything = root.to_path_buf();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else {
                    let _ = paths.send(everything.clone());
                    return;
                };
                if event.need_rescan() {
                    let _ = paths.send(everything.clone());
                }
                // Reading a file is an event too on Linux, and the app reads files on changes.
                if matches!(event.kind, EventKind::Access(_)) {
                    return;
                }
                let folders = of_interest.lock().unwrap_or_else(PoisonError::into_inner);
                for path in event.paths {
                    if path.parent().is_some_and(|parent| folders.contains(parent)) {
                        let _ = paths.send(path);
                    }
                }
            })?;
        if !PER_FOLDER {
            watcher.watch(root, RecursiveMode::Recursive)?;
        }
        std::thread::spawn(move || {
            while let Ok(first) = incoming.recv() {
                let started = Instant::now();
                let mut changed = HashSet::from([first]);
                while started.elapsed() < LONGEST_WAIT {
                    match incoming.recv_timeout(QUIET) {
                        Ok(path) => {
                            changed.insert(path);
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                on_change(changed);
            }
        });
        Ok(Self { watcher, folders })
    }

    pub fn set_folders(&mut self, new: HashSet<PathBuf>) {
        let old = {
            let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
            if *folders == new {
                return;
            }
            std::mem::replace(&mut *folders, new.clone())
        };
        if PER_FOLDER {
            for gone in old.difference(&new) {
                let _ = self.watcher.unwatch(gone);
            }
            for added in new.difference(&old) {
                // A folder that cannot be watched still works, with a manual refresh.
                let _ = self.watcher.watch(added, RecursiveMode::NonRecursive);
            }
        }
    }
}
