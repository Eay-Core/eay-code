//! The changed files next to the tree, and the diff in the middle of the window.

use std::collections::VecDeque;

use crate::git::{Action, FileChange, GitWatch, Kind, Line, Status};

#[derive(Default)]
pub struct Changes {
    /// `None` outside a repository.
    pub status: Option<Status>,
    /// The panel shows the changes and not the tree.
    pub open: bool,
    pub selected: Option<FileChange>,
    /// For the next commit.
    pub message: String,
    pub diff: Option<Diff>,
    /// The diff is in front of the open files.
    pub diff_shown: bool,
    /// What git does now, and what comes after it. Two at once would lock each other out.
    pub waiting: VecDeque<Action>,
    pub watch: Option<GitWatch>,
}

pub struct Diff {
    pub entry: FileChange,
    /// `None` while git still works on it.
    pub lines: Option<Result<Vec<Line>, String>>,
    /// The longest line.
    pub columns: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Head { staged: bool, count: usize },
    File(FileChange),
}

impl Changes {
    pub fn rows(&self) -> Vec<Row> {
        let Some(status) = &self.status else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for (staged, entries) in [(true, &status.staged), (false, &status.unstaged)] {
            if !entries.is_empty() {
                let count = entries.len();
                rows.push(Row::Head { staged, count });
                rows.extend(entries.iter().cloned().map(Row::File));
            }
        }
        rows
    }

    pub fn count(&self) -> usize {
        let count = |status: &Status| status.staged.len() + status.unstaged.len();
        self.status.as_ref().map_or(0, count)
    }

    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        let is_it = |row: &Row| matches!(row, Row::File(entry) if entry == selected);
        self.rows().iter().position(is_it)
    }

    /// Moves the selection by `step` files. Without one, it goes to the first file.
    pub fn move_by(&mut self, step: isize) {
        let mut files = self.rows();
        files.retain(|row| matches!(row, Row::File(_)));
        let is_it =
            |row: &Row| matches!(row, Row::File(entry) if Some(entry) == self.selected.as_ref());
        let index = files.iter().position(is_it).map_or(0, |index| {
            let last = files.len() as isize - 1;
            (index as isize).saturating_add(step).clamp(0, last) as usize
        });
        self.selected = match files.into_iter().nth(index) {
            Some(Row::File(entry)) => Some(entry),
            _ => None,
        };
    }

    /// Takes over a new state. A file that was staged in the meantime stays selected.
    pub fn set_status(&mut self, status: Option<Status>) {
        self.status = status;
        let find = |old: &FileChange| {
            let status = self.status.as_ref()?;
            let mut same: Vec<_> = status.staged.iter().chain(&status.unstaged).collect();
            same.retain(|entry| entry.path == old.path);
            let side = same.iter().find(|entry| entry.staged == old.staged);
            side.or(same.first()).map(|entry| (*entry).clone())
        };
        let selected = self.selected.as_ref().and_then(find);
        let shown = self.diff.as_ref().map(|diff| find(&diff.entry));
        self.selected = selected;
        match shown {
            Some(Some(entry)) => {
                if let Some(diff) = &mut self.diff {
                    diff.entry = entry;
                }
            }
            Some(None) => self.close_diff(),
            None => {}
        }
    }

    pub fn close_diff(&mut self) {
        self.diff = None;
        self.diff_shown = false;
    }

    pub fn show_diff(&mut self, entry: FileChange) {
        self.selected = Some(entry.clone());
        self.diff_shown = true;
        if self.diff.as_ref().is_none_or(|diff| diff.entry != entry) {
            self.diff = Some(Diff {
                entry,
                lines: None,
                columns: 0,
            });
        }
    }

    /// The files that stand for "all" on one side.
    pub fn all(&self, staged: bool) -> Vec<FileChange> {
        let Some(status) = &self.status else {
            return Vec::new();
        };
        let side = if staged {
            &status.staged
        } else {
            &status.unstaged
        };
        side.clone()
    }
}

/// Git cannot go back to "before" while a merge has not been resolved.
pub fn can_discard(entry: &FileChange) -> bool {
    !entry.staged && entry.kind != Kind::Conflict
}
