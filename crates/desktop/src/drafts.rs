//! Unsaved edits, kept outside the project so that closing the window or a crash loses nothing.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::editor::file::{print_of, Encoding, Format};

/// Typing without a pause this long is written once.
const QUIET: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    path: PathBuf,
    pub lines: Vec<String>,
    crlf: bool,
    encoding: String,
    /// Names the file on disk that the edits were made to.
    pub disk: Option<u64>,
}

const ENCODINGS: [Encoding; 4] = [
    Encoding::Utf8,
    Encoding::Utf8Mark,
    Encoding::Utf16Little,
    Encoding::Utf16Big,
];

impl Draft {
    pub fn new(lines: Vec<String>, format: Format, disk: Option<u64>) -> Self {
        Self {
            path: PathBuf::new(),
            lines,
            crlf: format.crlf,
            encoding: format.encoding.name().to_string(),
            disk,
        }
    }

    pub fn format(&self) -> Format {
        let known = ENCODINGS.into_iter().find(|e| e.name() == self.encoding);
        Format {
            encoding: known.unwrap_or_default(),
            crlf: self.crlf,
        }
    }
}

fn file_for(dir: &Path, path: &Path) -> PathBuf {
    let name = print_of(path.to_string_lossy().as_bytes());
    dir.join(format!("{name:016x}.json"))
}

pub fn load(dir: &Path, path: &Path) -> Option<Draft> {
    let text = fs::read_to_string(file_for(dir, path)).ok()?;
    let draft: Draft = serde_json::from_str(&text).ok()?;
    (draft.path == path).then_some(draft)
}

pub fn write(dir: &Path, path: &Path, draft: Option<&Draft>) {
    let file = file_for(dir, path);
    let result = match draft {
        None => match fs::remove_file(&file) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
        Some(draft) => fs::create_dir_all(dir).and_then(|()| {
            let draft = Draft {
                path: path.to_path_buf(),
                ..draft.clone()
            };
            let half = file.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&half, serde_json::to_vec(&draft)?)?;
            fs::rename(&half, &file)
        }),
    };
    if let Err(err) = result {
        eprintln!(
            "eay-code: cannot keep unsaved edits in {}: {err}",
            file.display()
        );
    }
}

/// Writes drafts in the background. Dropping it writes what is left.
pub struct Drafts {
    pub dir: PathBuf,
    news: Option<Sender<(PathBuf, Option<Draft>)>>,
    thread: Option<JoinHandle<()>>,
}

impl Drafts {
    pub fn new(dir: PathBuf) -> Self {
        let (news, incoming) = channel::<(PathBuf, Option<Draft>)>();
        let place = dir.clone();
        let thread = std::thread::spawn(move || {
            while let Ok((path, draft)) = incoming.recv() {
                let mut waiting = HashMap::from([(path, draft)]);
                let ended = loop {
                    match incoming.recv_timeout(QUIET) {
                        Ok((path, draft)) => waiting.insert(path, draft),
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    };
                };
                for (path, draft) in waiting {
                    write(&place, &path, draft.as_ref());
                }
                if ended {
                    break;
                }
            }
        });
        Self {
            dir,
            news: Some(news),
            thread: Some(thread),
        }
    }

    pub fn set(&self, path: &Path, draft: Option<Draft>) {
        if let Some(news) = &self.news {
            let _ = news.send((path.to_path_buf(), draft));
        }
    }
}

impl Drop for Drafts {
    fn drop(&mut self) {
        self.news = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
