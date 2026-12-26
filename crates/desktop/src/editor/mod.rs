//! A file in a tab: its text, its place on disk, and what the keyboard and mouse do to it.

pub mod file;
pub mod syntax;
pub mod text;
pub mod view;

use std::io;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use eayui_components::CodeTokenKind as Kind;
use eayui_core::{ModifiersState, NamedKey};

use crate::drafts::{self, Draft};
use file::{Format, Loaded, SaveError};
use syntax::{Language, Syntax};
use text::{cells, column_of, Change, Move, Pos, Text};

const MULTI_CLICK: Duration = Duration::from_millis(400);

struct Press {
    at: Pos,
    when: Instant,
    clicks: u8,
    held: bool,
    /// What the first click of this press selected.
    kept: (Pos, Pos),
}

pub struct Document {
    pub text: Text,
    pub format: Format,
    /// Names the file on disk as it was last read or written. `None` when there is no file.
    disk: Option<u64>,
    pub read_only: Option<String>,
    syntax: Option<Syntax>,
    /// The text changed since it was last given to the parser.
    unparsed: bool,
    parsing: bool,
    /// The changes since then, which the result does not know about.
    since: Vec<Change>,
    /// What is on disk now, when it changed while there were unsaved edits.
    pub conflict: Option<Box<Loaded>>,
    /// The state of the text that is being written.
    saving: Option<u64>,
    /// The version of the text that the draft has.
    drafted: u64,
    /// The cursor has to be brought into view.
    pub reveal: bool,
    press: Option<Press>,
    /// Columns of the longest line.
    pub columns: usize,
}

/// Characters next to each other with the same colour.
#[derive(Debug, PartialEq)]
pub struct Piece {
    pub column: usize,
    pub width: usize,
    pub text: String,
    pub kind: Kind,
}

fn longest(lines: &[String]) -> usize {
    // Bytes are never fewer than columns, except for tabs.
    let bytes = |line: &String| line.len() + line.matches('\t').count() * (text::TAB - 1);
    let line = lines.iter().max_by_key(|line| bytes(line));
    line.map_or(0, bytes)
}

impl Document {
    /// Reads the file, and the edits that were not saved the last time.
    pub fn open(path: &Path, drafts: Option<&Path>) -> io::Result<Self> {
        let draft = drafts.and_then(|dir| drafts::load(dir, path));
        let loaded = match file::load(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => match &draft {
                Some(draft) => {
                    let mut document = Self::new(path, Vec::new(), draft.format(), None);
                    document.restore(draft);
                    return Ok(document);
                }
                None => return Err(err),
            },
            result => result?,
        };
        let mut document = Self::new(path, loaded.lines, loaded.format, Some(loaded.print));
        document.read_only = loaded.read_only;
        if document.read_only.is_some() {
            document.syntax = None;
        } else if let Some(draft) = draft.filter(|draft| draft.lines != document.text.lines()) {
            if Some(draft.disk) != Some(document.disk) {
                document.conflict = Some(Box::new(Loaded {
                    lines: document.text.lines().to_vec(),
                    format: document.format,
                    print: document.disk.unwrap_or_default(),
                    read_only: None,
                }));
            }
            document.restore(&draft);
        }
        Ok(document)
    }

    fn new(path: &Path, lines: Vec<String>, format: Format, disk: Option<u64>) -> Self {
        let text = Text::new(lines);
        Self {
            syntax: Language::of(path).and_then(|lang| Syntax::parse(lang, text.lines())),
            columns: longest(text.lines()),
            text,
            unparsed: false,
            parsing: false,
            since: Vec::new(),
            format,
            disk,
            read_only: None,
            conflict: None,
            saving: None,
            drafted: 0,
            reveal: false,
            press: None,
        }
    }

    fn restore(&mut self, draft: &Draft) {
        self.text.take_over(draft.lines.clone());
        if self.disk.is_none() {
            self.text.set_unsaved();
        }
        self.drafted = self.text.version;
        self.edited();
        // This runs in the background already.
        if let Some((syntax, lines)) = self.take_unparsed() {
            self.parsed(syntax.parse_again(&lines));
        }
    }

    /// Follows the file on disk. `fresh` was just read.
    pub fn refresh(&mut self, fresh: Self) {
        // While a file is written, someone else's change cannot be told from ours. It is read
        // again afterwards.
        if self.saving.is_some() || fresh.disk == self.disk {
            return;
        }
        if self.read_only.is_some() || fresh.read_only.is_some() {
            if !self.text.is_changed() {
                *self = fresh;
            }
            return;
        }
        // `fresh` may hold a draft. What is on disk is below it.
        let loaded = match fresh.conflict {
            Some(loaded) => *loaded,
            None => {
                let mut text = fresh.text;
                while text.is_changed() {
                    let before = text.version;
                    text.undo();
                    if text.version == before {
                        return;
                    }
                }
                Loaded {
                    lines: text.lines().to_vec(),
                    format: fresh.format,
                    print: fresh.disk.unwrap_or_default(),
                    read_only: None,
                }
            }
        };
        if self.text.is_changed() && self.text.lines() != loaded.lines {
            self.conflict = Some(Box::new(loaded));
        } else {
            self.accept(loaded);
        }
    }

    /// The file is gone. Returns whether there are edits left to keep.
    pub fn file_gone(&mut self) -> bool {
        self.disk = None;
        self.conflict = None;
        self.text.is_changed()
    }

    fn accept(&mut self, loaded: Loaded) {
        self.text.take_over(loaded.lines);
        let mark = self.text.mark();
        self.text.set_saved(mark);
        self.format = loaded.format;
        self.disk = Some(loaded.print);
        self.conflict = None;
        self.edited();
    }

    /// Answers a conflict with the version on disk. Undo brings the edits back.
    pub fn use_disk(&mut self) {
        if let Some(loaded) = self.conflict.take() {
            self.accept(*loaded);
        }
    }

    /// Answers a conflict with the edits. Saving now replaces the version on disk.
    pub fn keep_mine(&mut self) {
        if let Some(loaded) = self.conflict.take() {
            self.disk = Some(loaded.print);
        }
    }

    pub fn is_changed(&self) -> bool {
        self.text.is_changed()
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.saving.is_none() && !self.unparsed && !self.parsing
    }

    /// What to write, and what should be on disk before that.
    pub fn start_saving(&mut self) -> Option<(Vec<u8>, Option<u64>)> {
        if self.saving.is_some() || self.conflict.is_some() || self.read_only.is_some() {
            return None;
        }
        self.saving = Some(self.text.mark());
        Some((file::encode(self.text.lines(), self.format), self.disk))
    }

    pub fn saved(&mut self, result: &Result<u64, SaveError>) {
        let mark = self.saving.take();
        if let (Ok(print), Some(mark)) = (result, mark) {
            self.disk = Some(*print);
            self.text.set_saved(mark);
            // The draft may be out of date, or not needed any more.
            self.drafted = u64::MAX;
        }
    }

    /// The new draft when it has to change: `Some(None)` removes it.
    pub fn take_draft(&mut self) -> Option<Option<Draft>> {
        if self.drafted == self.text.version || self.saving.is_some() {
            return None;
        }
        self.drafted = self.text.version;
        Some(
            self.is_changed()
                .then(|| Draft::new(self.text.lines().to_vec(), self.format, self.disk)),
        )
    }

    /// The draft has to be written again, for example under another name.
    pub fn forget_draft(&mut self) {
        self.drafted = u64::MAX;
    }

    /// Call after every edit.
    pub fn edited(&mut self) {
        let changes = self.text.take_changes();
        if changes.is_empty() {
            return;
        }
        for change in &changes {
            let new = change.start.line..=change.new_end.line;
            if let Some(lines) = self.text.lines().get(new) {
                self.columns = self.columns.max(longest(lines));
            }
        }
        if let Some(syntax) = &mut self.syntax {
            syntax.shift(&changes);
            self.unparsed = true;
            if self.parsing {
                self.since.extend(changes);
            }
        }
    }

    /// What the parser has to look at in the background, one piece of work at a time.
    pub fn take_unparsed(&mut self) -> Option<(Syntax, Vec<String>)> {
        if !self.unparsed || self.parsing {
            return None;
        }
        self.unparsed = false;
        self.parsing = true;
        Some((self.syntax.clone()?, self.text.lines().to_vec()))
    }

    pub fn parsed(&mut self, syntax: Option<Syntax>) {
        if !std::mem::take(&mut self.parsing) {
            return;
        }
        let since = std::mem::take(&mut self.since);
        if let Some(mut syntax) = syntax {
            syntax.shift(&since);
            self.syntax = Some(syntax);
        }
    }

    /// Runs an edit, unless the file is read-only.
    pub fn edit(&mut self, change: impl FnOnce(&mut Text)) {
        if self.read_only.is_none() {
            change(&mut self.text);
            self.edited();
            self.reveal = true;
        }
    }

    pub fn select(&mut self, start: Pos, end: Pos) {
        self.text.select(start, end);
        self.reveal = true;
    }

    /// Returns `false` for a key that means nothing here. `page` is the number of lines in view.
    pub fn key(&mut self, key: NamedKey, mods: ModifiersState, page: usize) -> bool {
        let extend = mods.shift_key();
        let mac = cfg!(target_os = "macos");
        let word = if mac {
            mods.alt_key()
        } else {
            mods.control_key()
        };
        let far = mac && mods.super_key();
        let page = page.saturating_sub(1).max(1) as isize;
        let go = match key {
            NamedKey::ArrowLeft if far => Move::LineStart,
            NamedKey::ArrowRight if far => Move::LineEnd,
            NamedKey::ArrowUp if far => Move::Start,
            NamedKey::ArrowDown if far => Move::End,
            NamedKey::ArrowLeft if word => Move::WordLeft,
            NamedKey::ArrowRight if word => Move::WordRight,
            NamedKey::ArrowLeft => Move::Left,
            NamedKey::ArrowRight => Move::Right,
            NamedKey::ArrowUp => Move::Lines(-1),
            NamedKey::ArrowDown => Move::Lines(1),
            NamedKey::PageUp => Move::Lines(-page),
            NamedKey::PageDown => Move::Lines(page),
            NamedKey::Home if mods.control_key() => Move::Start,
            NamedKey::End if mods.control_key() => Move::End,
            NamedKey::Home => Move::LineStart,
            NamedKey::End => Move::LineEnd,
            NamedKey::Enter => {
                self.edit(Text::new_line);
                return true;
            }
            NamedKey::Space => {
                self.edit(|text| text.type_text(" "));
                return true;
            }
            NamedKey::Tab if extend => {
                self.edit(Text::outdent);
                return true;
            }
            NamedKey::Tab => {
                self.edit(Text::indent);
                return true;
            }
            NamedKey::Backspace => {
                let to = if far {
                    Move::LineStart
                } else if word {
                    Move::WordLeft
                } else {
                    Move::Left
                };
                self.edit(|text| text.delete(to));
                return true;
            }
            NamedKey::Delete => {
                self.edit(|text| text.delete(if word { Move::WordRight } else { Move::Right }));
                return true;
            }
            _ => return false,
        };
        self.text.go(go, extend);
        self.reveal = true;
        true
    }

    /// The pointer is held down at a line and column.
    pub fn pointer(&mut self, line: usize, column: f32) {
        let at = self.text.pos_at(line, column);
        if let Some(press) = self.press.as_ref().filter(|press| press.held) {
            let (start, end) = press.kept;
            let here = match press.clicks {
                2 => self.text.word_at(at),
                3 => (Pos::new(at.line, 0), Pos::new(at.line + 1, 0)),
                _ => (at, at),
            };
            if at < start {
                self.text.select(end, here.0);
            } else {
                self.text.select(start, here.1.max(end));
            }
            return;
        }
        let now = Instant::now();
        let clicks = match &self.press {
            Some(old) if old.at == at && now - old.when < MULTI_CLICK => old.clicks % 3 + 1,
            _ => 1,
        };
        let kept = match clicks {
            2 => self.text.word_at(at),
            3 => (Pos::new(at.line, 0), Pos::new(at.line + 1, 0)),
            _ => (at, at),
        };
        self.text.select(kept.0, kept.1);
        self.press = Some(Press {
            at,
            when: now,
            clicks,
            held: true,
            kept,
        });
    }

    pub fn pointer_up(&mut self) {
        if let Some(press) = &mut self.press {
            press.held = false;
        }
    }

    pub fn cursor_column(&self) -> usize {
        let head = self.text.selection.head;
        column_of(&self.text.lines()[head.line], head.byte)
    }

    /// The visible part of each line in `rows`, cut into pieces of one colour.
    pub fn pieces(&self, rows: Range<usize>, columns: Range<usize>) -> Vec<Vec<Piece>> {
        let lines = self.text.lines();
        let kinds = self.syntax.as_ref();
        let kinds = kinds.map(|syntax| syntax.kinds(lines, rows.clone()));
        rows.clone()
            .map(|row| {
                let kinds = kinds.as_ref().map(|kinds| &kinds[row - rows.start]);
                pieces(&lines[row], kinds.map(Vec::as_slice), &columns)
            })
            .collect()
    }
}

fn pieces(line: &str, kinds: Option<&[Kind]>, columns: &Range<usize>) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let shown = cells(line)
        .skip_while(|(_, column, width, _)| column + width <= columns.start)
        .take_while(|(_, column, ..)| *column < columns.end);
    for (byte, column, width, text) in shown {
        if text.trim().is_empty() || text.starts_with(char::is_control) {
            continue;
        }
        let kind = kinds.map_or(Kind::Plain, |kinds| kinds[byte]);
        // Characters from other fonts may have another width, so each gets its own place.
        let simple = |text: &str| {
            let mut chars = text.chars();
            chars.next().is_some_and(crate::terminal::is_in_mono_font) && chars.next().is_none()
        };
        if let Some(last) = pieces.last_mut() {
            let gap = column - (last.column + last.width);
            let joins = last.kind == kind
                && gap < 4
                && simple(text)
                && last.text.chars().all(crate::terminal::is_in_mono_font);
            if joins {
                last.text.extend(std::iter::repeat_n(' ', gap));
                last.text.push_str(text);
                last.width += gap + width;
                continue;
            }
        }
        pieces.push(Piece {
            column,
            width,
            text: text.to_string(),
            kind,
        });
    }
    pieces
}

/// The search in the open file.
#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub replacing: bool,
    pub wanted: String,
    pub new: String,
    pub exact_case: bool,
    pub found: Vec<(Pos, Pos)>,
    /// What `found` belongs to.
    of: Option<(std::path::PathBuf, u64, String, bool)>,
}

impl Find {
    /// Searches again if something changed since the last time.
    pub fn refresh(&mut self, path: &Path, document: &Document) {
        let (version, exact) = (document.text.version, self.exact_case);
        let current = self.of.as_ref().is_some_and(|of| {
            of.0 == path && of.1 == version && of.2 == self.wanted && of.3 == exact
        });
        if !current {
            self.found = document.text.find(&self.wanted, exact);
            self.of = Some((path.to_path_buf(), version, self.wanted.clone(), exact));
        }
    }

    /// The match that is selected.
    pub fn current(&self, document: &Document) -> Option<usize> {
        let selection = document.text.selection;
        let place = (selection.start(), selection.end());
        self.found.binary_search(&place).ok()
    }

    /// Selects the next match after the cursor, or the one before it.
    pub fn step(&self, document: &mut Document, back: bool) {
        let selection = document.text.selection;
        let next = if back {
            let before = self.found.iter().rfind(|m| m.0 < selection.start());
            before.or(self.found.last())
        } else {
            let from = if selection.is_empty() {
                selection.end()
            } else {
                selection.end().max(selection.start())
            };
            let after = self.found.iter().find(|m| m.0 >= from);
            after.or(self.found.first())
        };
        if let Some((start, end)) = next {
            document.select(*start, *end);
        }
    }

    pub fn replace_one(&mut self, path: &Path, document: &mut Document) {
        if let Some(index) = self.current(document) {
            let (start, end) = self.found[index];
            document.edit(|text| text.replace(start, end, &self.new));
            self.refresh(path, document);
        }
        self.step(document, false);
    }

    pub fn replace_all(&mut self, document: &mut Document) {
        document.edit(|text| text.replace_all(&self.found, &self.new));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn long_lines_are_cut_to_what_is_in_view() {
        let line = "ab cd".repeat(100);
        let shown = pieces(&line, None, &(5..9));
        assert_eq!(shown[0].column, 5);
        assert_eq!(shown[0].text, "ab c");
        let shown = pieces("\tlet 日x", None, &(0..80));
        let places: Vec<_> = shown.iter().map(|p| (p.column, p.text.as_str())).collect();
        assert_eq!(places, [(4, "let"), (8, "日"), (10, "x")]);
    }

    #[test]
    fn unsaved_edits_survive_a_change_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one\n").unwrap();
        let open = || Document::open(&path, None).unwrap();
        let mut document = open();
        fs::write(&path, "two\n").unwrap();
        document.refresh(open());
        assert_eq!(document.text.lines(), ["two", ""]);
        assert!(!document.is_changed());

        document.edit(|text| text.type_text("my "));
        fs::write(&path, "three\n").unwrap();
        document.refresh(open());
        assert_eq!(document.text.lines(), ["my two", ""]);
        assert!(document.conflict.is_some());
        assert!(document.start_saving().is_none());
        document.use_disk();
        assert_eq!(document.text.lines(), ["three", ""]);
        assert!(!document.is_changed());
        document.text.undo();
        assert_eq!(document.text.lines(), ["my two", ""]);
        assert!(document.is_changed());
    }

    #[test]
    fn a_draft_brings_unsaved_edits_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one\r\n").unwrap();
        let mut document = Document::open(&path, None).unwrap();
        document.edit(|text| text.type_text("new "));
        let draft = document.take_draft().unwrap().unwrap();
        assert!(document.take_draft().is_none());
        drafts::write(dir.path(), &path, Some(&draft));

        let mut document = Document::open(&path, Some(dir.path())).unwrap();
        assert_eq!(document.text.lines(), ["new one", ""]);
        assert!(document.is_changed() && document.conflict.is_none());
        document.text.undo();
        assert!(!document.is_changed());

        fs::write(&path, "theirs\r\n").unwrap();
        let document = Document::open(&path, Some(dir.path())).unwrap();
        assert_eq!(document.text.lines(), ["new one", ""]);
        assert!(document.conflict.is_some());

        fs::remove_file(&path).unwrap();
        let mut document = Document::open(&path, Some(dir.path())).unwrap();
        assert!(document.is_changed());
        let (bytes, known) = document.start_saving().unwrap();
        assert_eq!((bytes.as_slice(), known), (&b"new one\r\n"[..], None));
    }
}
