//! Text that can be edited: lines, the cursor, and undo.

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use unicode_width::UnicodeWidthStr;

pub const TAB: usize = 4;

/// A place between two characters. `byte` counts from the start of the line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: usize,
    pub byte: usize,
}

impl Pos {
    pub fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }
}

/// `head` is where the cursor is. Without selected text both are the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn at(pos: Pos) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn start(self) -> Pos {
        self.anchor.min(self.head)
    }

    pub fn end(self) -> Pos {
        self.anchor.max(self.head)
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }
}

/// One replaced piece of text, in the terms that the syntax parser needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start: Pos,
    pub old_end: Pos,
    pub new_end: Pos,
}

#[derive(Debug, Clone)]
struct Edit {
    start: Pos,
    old: String,
    new: String,
}

#[derive(Debug, Clone)]
struct Step {
    id: u64,
    edits: Vec<Edit>,
    before: Selection,
    after: Selection,
    /// More typing or deleting at the same place joins this step.
    open: Option<Typing>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typing {
    Insert,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// Lines down, or up when negative.
    Lines(isize),
    /// The first character that is not a space, or the very start.
    LineStart,
    LineEnd,
    Start,
    End,
}

#[derive(Debug, Clone)]
pub struct Text {
    lines: Vec<String>,
    pub selection: Selection,
    /// The column that the cursor keeps while it moves over shorter lines.
    goal: Option<usize>,
    done: Vec<Step>,
    undone: Vec<Step>,
    last_id: u64,
    /// The step after which the text was the same as on disk.
    saved: Option<u64>,
    /// Changes with every edit.
    pub version: u64,
    changes: Vec<Change>,
}

fn end_of(start: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(last) => Pos::new(
            start.line + text.matches('\n').count(),
            text.len() - last - 1,
        ),
        None => Pos::new(start.line, start.byte + text.len()),
    }
}

/// The characters of a line as the user sees them: first byte, first column, columns, text.
pub fn cells(line: &str) -> impl Iterator<Item = (usize, usize, usize, &str)> {
    let mut column = 0;
    line.grapheme_indices(true).map(move |(byte, text)| {
        let width = match text {
            "\t" => TAB - column % TAB,
            _ => text.width().clamp(1, 2),
        };
        let at = column;
        column += width;
        (byte, at, width, text)
    })
}

pub fn column_of(line: &str, byte: usize) -> usize {
    cells(line)
        .take_while(|(start, ..)| *start < byte)
        .last()
        .map_or(0, |(_, column, width, _)| column + width)
}

/// The place in `line` that is closest to `column`.
fn byte_at(line: &str, column: f32) -> usize {
    cells(line)
        .find(|(_, start, width, _)| column < *start as f32 + *width as f32 / 2.0)
        .map_or(line.len(), |(byte, ..)| byte)
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphanumeric() || c == '_')
}

impl Text {
    pub fn new(mut lines: Vec<String>) -> Self {
        if lines.is_empty() {
            lines.push(String::new());
        }
        Self {
            lines,
            selection: Selection::default(),
            goal: None,
            done: Vec::new(),
            undone: Vec::new(),
            last_id: 0,
            saved: Some(0),
            version: 0,
            changes: Vec::new(),
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    fn state(&self) -> u64 {
        self.done.last().map_or(0, |step| step.id)
    }

    /// Names the text as it is now, for [`Self::set_saved`].
    pub fn mark(&mut self) -> u64 {
        self.pause();
        self.state()
    }

    pub fn set_saved(&mut self, mark: u64) {
        self.saved = Some(mark);
    }

    /// The text is not on disk, whatever is undone.
    pub fn set_unsaved(&mut self) {
        self.saved = None;
    }

    pub fn is_changed(&self) -> bool {
        self.saved != Some(self.state())
    }

    /// The changes since the last call.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    fn last(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos::new(line, self.lines[line].len())
    }

    /// The nearest place that exists.
    pub fn clamp(&self, pos: Pos) -> Pos {
        let Some(line) = self.lines.get(pos.line) else {
            return self.last();
        };
        let mut byte = pos.byte.min(line.len());
        while !line.is_char_boundary(byte) {
            byte -= 1;
        }
        Pos::new(pos.line, byte)
    }

    pub fn slice(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.byte..end.byte].to_string();
        }
        let mut text = self.lines[start.line][start.byte..].to_string();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.byte]);
        text
    }

    pub fn selected(&self) -> String {
        self.slice(self.selection.start(), self.selection.end())
    }

    /// Changes the lines and nothing else. Returns the end of the new text.
    fn splice(&mut self, start: Pos, end: Pos, new: &str) -> Pos {
        let before: usize = self.lines[..start.line].iter().map(|l| l.len() + 1).sum();
        let start_byte = before + start.byte;
        let removed: usize = if start.line == end.line {
            end.byte - start.byte
        } else {
            let whole: usize = self.lines[start.line..end.line]
                .iter()
                .map(|line| line.len() + 1)
                .sum();
            whole - start.byte + end.byte
        };
        let tail = self.lines[end.line][end.byte..].to_string();
        let mut parts: Vec<String> = new.split('\n').map(str::to_string).collect();
        parts[0].insert_str(0, &self.lines[start.line][..start.byte]);
        if let Some(last) = parts.last_mut() {
            last.push_str(&tail);
        }
        self.lines.splice(start.line..=end.line, parts);
        let new_end = end_of(start, new);
        self.changes.push(Change {
            start_byte,
            old_end_byte: start_byte + removed,
            new_end_byte: start_byte + new.len(),
            start,
            old_end: end,
            new_end,
        });
        self.version += 1;
        new_end
    }

    /// Replaces pieces of text in one undo step. The pieces must be in order and apart.
    pub fn replace_all(&mut self, pieces: &[(Pos, Pos)], new: &str) {
        let edits = pieces.iter().map(|piece| (*piece, new.to_string()));
        self.edit(edits.collect(), None, None);
    }

    pub fn replace(&mut self, start: Pos, end: Pos, new: &str) {
        self.edit(vec![((start, end), new.to_string())], None, None);
    }

    /// `after` is the selection afterwards. Without it, the cursor goes to the end of the last
    /// new text.
    fn edit(
        &mut self,
        pieces: Vec<((Pos, Pos), String)>,
        after: Option<Selection>,
        open: Option<Typing>,
    ) {
        let before = self.selection;
        let mut edits = Vec::new();
        let mut end = None;
        // From the back, so that the places before an edit stay right.
        for ((from, to), new) in pieces.into_iter().rev() {
            let old = self.slice(from, to);
            if old == new {
                continue;
            }
            let new_end = self.splice(from, to, &new);
            end.get_or_insert((from, new_end, edits.len()));
            edits.push(Edit {
                start: from,
                old,
                new,
            });
        }
        self.goal = None;
        let Some((_, new_end, _)) = end else {
            if let Some(after) = after {
                self.selection = after;
            }
            return;
        };
        // Edits before the last one may have moved it.
        let moved = edits[1..].iter().fold(new_end, |pos, edit| {
            shift(
                pos,
                end_of(edit.start, &edit.old),
                end_of(edit.start, &edit.new),
            )
        });
        self.selection = self.clamp_selection(after.unwrap_or(Selection::at(moved)));
        self.undone.clear();
        self.last_id += 1;
        let joins = open.is_some()
            && self.saved != Some(self.state())
            && self
                .done
                .last()
                .is_some_and(|step| step.open == open && step.after == before);
        match self.done.last_mut() {
            Some(step) if joins => {
                step.id = self.last_id;
                step.edits.extend(edits);
                step.after = self.selection;
            }
            _ => self.done.push(Step {
                id: self.last_id,
                edits,
                before,
                after: self.selection,
                open,
            }),
        }
    }

    fn clamp_selection(&self, selection: Selection) -> Selection {
        Selection {
            anchor: self.clamp(selection.anchor),
            head: self.clamp(selection.head),
        }
    }

    /// What follows is a new undo step.
    fn pause(&mut self) {
        if let Some(step) = self.done.last_mut() {
            step.open = None;
        }
    }

    pub fn undo(&mut self) {
        let Some(step) = self.done.pop() else {
            return;
        };
        for edit in step.edits.iter().rev() {
            let end = end_of(edit.start, &edit.new);
            self.splice(edit.start, end, &edit.old);
        }
        self.selection = step.before;
        self.goal = None;
        self.undone.push(step);
        self.pause();
    }

    pub fn redo(&mut self) {
        let Some(step) = self.undone.pop() else {
            return;
        };
        for edit in &step.edits {
            let end = end_of(edit.start, &edit.old);
            self.splice(edit.start, end, &edit.new);
        }
        self.selection = step.after;
        self.goal = None;
        self.done.push(step);
        self.pause();
    }

    fn put(&mut self, text: &str, open: Option<Typing>) {
        let (start, end) = (self.selection.start(), self.selection.end());
        self.edit(vec![((start, end), text.to_string())], None, open);
    }

    pub fn type_text(&mut self, text: &str) {
        // A space ends the undo step, so that undo goes back by words.
        self.put(text, Some(Typing::Insert));
        if text.ends_with(char::is_whitespace) {
            self.pause();
        }
    }

    pub fn paste(&mut self, text: &str) {
        self.put(&text.replace("\r\n", "\n").replace('\r', "\n"), None);
    }

    /// A new line with the same indentation, and more after an opening bracket.
    pub fn new_line(&mut self) {
        let start = self.selection.start();
        let line = &self.lines[start.line][..start.byte];
        let mut text = format!("\n{}", &line[..indent_of(line)]);
        if line.trim_end().ends_with(['{', '(', '[', ':']) {
            text.push_str(self.unit());
        }
        let end = self.selection.end();
        let rest = &self.lines[end.line][end.byte..];
        let closes =
            line.trim_end().ends_with(['{', '(', '[']) && rest.starts_with(['}', ')', ']']);
        if closes {
            let cursor = Selection::at(end_of(start, &text));
            text.push('\n');
            text.push_str(&line[..indent_of(line)]);
            self.edit(vec![((start, end), text)], Some(cursor), None);
        } else {
            self.put(&text, None);
        }
    }

    /// One level of indentation, as the rest of the file has it.
    fn unit(&self) -> &'static str {
        let indented = self.lines.iter().take(2000).filter_map(|line| {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            if line.starts_with('\t') {
                Some(0)
            } else {
                // A single space is mostly the inside of a block comment.
                Some(spaces).filter(|n| *n > 1 && *n < line.len())
            }
        });
        match indented.min() {
            Some(0) => "\t",
            Some(2 | 3) => "  ",
            _ => "    ",
        }
    }

    /// Indents the selected lines, or adds space at the cursor.
    pub fn indent(&mut self) {
        let unit = self.unit();
        if self.selection.start().line == self.selection.end().line {
            if unit == "\t" {
                return self.put(unit, None);
            }
            let start = self.selection.start();
            let column = column_of(&self.lines[start.line], start.byte);
            return self.put(&" ".repeat(unit.len() - column % unit.len()), None);
        }
        let edits: Vec<_> = self
            .selected_lines()
            .filter(|line| !self.lines[*line].is_empty())
            .map(|line| ((Pos::new(line, 0), Pos::new(line, 0)), unit.to_string()))
            .collect();
        self.edit_lines(edits);
    }

    pub fn outdent(&mut self) {
        let width = self.unit().len();
        let edits: Vec<_> = self
            .selected_lines()
            .filter_map(|line| {
                let text = &self.lines[line];
                let spaces = text.len() - text.trim_start_matches(' ').len();
                let remove = if text.starts_with('\t') {
                    1
                } else {
                    spaces.min(width.max(2))
                };
                (remove > 0).then(|| {
                    let piece = (Pos::new(line, 0), Pos::new(line, remove));
                    (piece, String::new())
                })
            })
            .collect();
        self.edit_lines(edits);
    }

    /// Edits at the start of lines that leave the same text selected.
    fn edit_lines(&mut self, edits: Vec<((Pos, Pos), String)>) {
        let follow = |mut pos: Pos| {
            for ((_, end), new) in &edits {
                if end.line == pos.line && pos.byte > 0 {
                    pos.byte = (pos.byte + new.len()).saturating_sub(end.byte);
                }
            }
            pos
        };
        let after = Selection {
            anchor: follow(self.selection.anchor),
            head: follow(self.selection.head),
        };
        self.edit(edits, Some(after), None);
    }

    /// A line whose start is the end of the selection does not count.
    fn selected_lines(&self) -> std::ops::RangeInclusive<usize> {
        let (start, end) = (self.selection.start(), self.selection.end());
        let last = if end.byte == 0 && end.line > start.line {
            end.line - 1
        } else {
            end.line
        };
        start.line..=last
    }

    /// Removes the selection, or what is between the cursor and where `to` leads.
    pub fn delete(&mut self, to: Move) {
        if !self.selection.is_empty() {
            return self.put("", None);
        }
        let head = self.selection.head;
        let other = self.moved(head, to);
        let piece = (head.min(other), head.max(other));
        self.edit(vec![(piece, String::new())], None, Some(Typing::Delete));
    }

    /// The selected text, or the whole line without a selection.
    pub fn copy(&self) -> String {
        if self.selection.is_empty() {
            format!("{}\n", self.lines[self.selection.head.line])
        } else {
            self.selected()
        }
    }

    pub fn cut(&mut self) -> String {
        let text = self.copy();
        if self.selection.is_empty() {
            let line = self.selection.head.line;
            let (start, end) = if line + 1 < self.lines.len() {
                (Pos::new(line, 0), Pos::new(line + 1, 0))
            } else if line > 0 {
                (Pos::new(line - 1, self.lines[line - 1].len()), self.last())
            } else {
                (Pos::new(0, 0), self.last())
            };
            self.replace(start, end, "");
        } else {
            self.put("", None);
        }
        text
    }

    pub fn select_all(&mut self) {
        self.select(Pos::default(), self.last());
    }

    pub fn select(&mut self, anchor: Pos, head: Pos) {
        self.pause();
        self.goal = None;
        self.selection = Selection {
            anchor: self.clamp(anchor),
            head: self.clamp(head),
        };
    }

    pub fn go(&mut self, to: Move, extend: bool) {
        self.pause();
        let selection = self.selection;
        let head = match to {
            // Without Shift, the arrows go to an end of the selection first.
            Move::Left if !extend && !selection.is_empty() => selection.start(),
            Move::Right if !extend && !selection.is_empty() => selection.end(),
            Move::Lines(count) => {
                let head = selection.head;
                let goal = self
                    .goal
                    .unwrap_or_else(|| column_of(&self.lines[head.line], head.byte));
                self.goal = Some(goal);
                match head.line.checked_add_signed(count) {
                    None => Pos::default(),
                    Some(line) if line >= self.lines.len() => self.last(),
                    Some(line) => Pos::new(line, byte_at(&self.lines[line], goal as f32)),
                }
            }
            _ => self.moved(selection.head, to),
        };
        if !matches!(to, Move::Lines(_)) {
            self.goal = None;
        }
        self.selection.head = head;
        if !extend {
            self.selection.anchor = head;
        }
    }

    fn moved(&self, from: Pos, to: Move) -> Pos {
        let line = self.lines[from.line].as_str();
        match to {
            Move::Left | Move::WordLeft if from.byte == 0 => match from.line {
                0 => from,
                above => Pos::new(above - 1, self.lines[above - 1].len()),
            },
            Move::Right | Move::WordRight if from.byte == line.len() => {
                if from.line + 1 < self.lines.len() {
                    Pos::new(from.line + 1, 0)
                } else {
                    from
                }
            }
            Move::Left => {
                let mut cursor = GraphemeCursor::new(from.byte, line.len(), true);
                let byte = cursor.prev_boundary(line, 0).ok().flatten().unwrap_or(0);
                Pos::new(from.line, byte)
            }
            Move::Right => {
                let mut cursor = GraphemeCursor::new(from.byte, line.len(), true);
                let byte = cursor.next_boundary(line, 0).ok().flatten();
                Pos::new(from.line, byte.unwrap_or(line.len()))
            }
            Move::WordLeft => {
                let byte = line[..from.byte]
                    .split_word_bound_indices()
                    .rev()
                    .find(|(_, word)| !word.trim().is_empty())
                    .map_or(0, |(byte, _)| byte);
                Pos::new(from.line, byte)
            }
            Move::WordRight => {
                let byte = line[from.byte..]
                    .split_word_bound_indices()
                    .find(|(_, word)| !word.trim().is_empty())
                    .map_or(line.len(), |(byte, word)| from.byte + byte + word.len());
                Pos::new(from.line, byte)
            }
            Move::Lines(_) => from,
            Move::LineStart => {
                let text = indent_of(line);
                Pos::new(from.line, if from.byte == text { 0 } else { text })
            }
            Move::LineEnd => Pos::new(from.line, line.len()),
            Move::Start => Pos::default(),
            Move::End => self.last(),
        }
    }

    pub fn pos_at(&self, line: usize, column: f32) -> Pos {
        match self.lines.get(line) {
            Some(text) => Pos::new(line, byte_at(text, column)),
            None => self.last(),
        }
    }

    pub fn word_at(&self, pos: Pos) -> (Pos, Pos) {
        let line = &self.lines[pos.line];
        let mut found = (pos.byte, pos.byte);
        for (byte, word) in line.split_word_bound_indices() {
            let end = byte + word.len();
            // At the end of a word, that word and not the space after it.
            if byte <= pos.byte && pos.byte <= end && (is_word(word) || pos.byte < end) {
                found = (byte, end);
                if is_word(word) {
                    break;
                }
            }
        }
        (Pos::new(pos.line, found.0), Pos::new(pos.line, found.1))
    }

    /// Everything in `lines` in the place of this text, as one undo step.
    pub fn take_over(&mut self, lines: Vec<String>) {
        let selection = self.selection;
        let end = self.last();
        let new = lines.join("\n");
        self.edit(vec![((Pos::default(), end), new)], Some(selection), None);
    }

    /// The places where `wanted` is. A match does not go over the end of a line.
    pub fn find(&self, wanted: &str, exact_case: bool) -> Vec<(Pos, Pos)> {
        let search = Search::new(wanted, exact_case);
        let mut found = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            for (start, end) in search.in_line(line) {
                found.push((Pos::new(index, start), Pos::new(index, end)));
            }
        }
        found
    }
}

/// Where `pos` is after the text that ended at `old_end` ends at `new_end`.
fn shift(pos: Pos, old_end: Pos, new_end: Pos) -> Pos {
    if pos < old_end {
        return pos;
    }
    Pos {
        line: pos.line + new_end.line - old_end.line,
        byte: if pos.line == old_end.line {
            pos.byte + new_end.byte - old_end.byte
        } else {
            pos.byte
        },
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// Looks for plain text, by default without a difference between `a` and `A`.
pub struct Search {
    wanted: Vec<char>,
    exact_case: bool,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Search {
    pub fn new(wanted: &str, exact_case: bool) -> Self {
        let wanted = wanted.chars();
        Self {
            wanted: if exact_case {
                wanted.collect()
            } else {
                wanted.map(fold).collect()
            },
            exact_case,
        }
    }

    /// First and last byte of each match.
    pub fn in_line<'a>(&'a self, line: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        let mut from = 0;
        std::iter::from_fn(move || {
            let first = *self.wanted.first()?;
            while from < line.len() {
                let start = if self.exact_case {
                    from + line[from..].find(first)?
                } else {
                    from + line[from..].find(|c| fold(c) == first)?
                };
                let mut rest = line[start..].chars();
                let same = self.wanted.iter().all(|wanted| {
                    rest.next()
                        .is_some_and(|c| c == *wanted || (!self.exact_case && fold(c) == *wanted))
                });
                if same {
                    from = line.len() - rest.as_str().len();
                    return Some((start, from));
                }
                from = start + line[start..].chars().next().map_or(1, char::len_utf8);
            }
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> Text {
        Text::new(source.split('\n').map(str::to_string).collect())
    }

    fn all(text: &Text) -> String {
        text.lines().join("\n")
    }

    fn cursor(text: &mut Text, line: usize, byte: usize) {
        text.select(Pos::new(line, byte), Pos::new(line, byte));
    }

    #[test]
    fn typing_is_undone_by_words() {
        let mut t = text("");
        for letter in ["o", "n", "e", " ", "t", "w", "o"] {
            t.type_text(letter);
        }
        assert_eq!(all(&t), "one two");
        t.undo();
        assert_eq!(all(&t), "one ");
        t.undo();
        assert_eq!(all(&t), "");
        t.redo();
        t.redo();
        assert_eq!(all(&t), "one two");
        assert_eq!(t.selection, Selection::at(Pos::new(0, 7)));
    }

    #[test]
    fn a_text_is_unchanged_again_after_undo_and_after_saving() {
        let mut t = text("a");
        assert!(!t.is_changed());
        t.type_text("b");
        assert!(t.is_changed());
        t.undo();
        assert!(!t.is_changed());
        t.redo();
        let mark = t.mark();
        t.type_text("c");
        t.set_saved(mark);
        assert!(t.is_changed());
        t.undo();
        assert!(!t.is_changed());
        t.undo();
        assert!(t.is_changed());
    }

    #[test]
    fn edits_over_several_lines_report_what_changed() {
        let mut t = text("one\ntwo\nthree");
        t.replace(Pos::new(0, 1), Pos::new(2, 2), "X\nY");
        assert_eq!(all(&t), "oX\nYree");
        let change = t.take_changes()[0];
        assert_eq!(
            (change.start_byte, change.old_end_byte, change.new_end_byte),
            (1, 10, 4)
        );
        assert_eq!(change.new_end, Pos::new(1, 1));
        t.undo();
        assert_eq!(all(&t), "one\ntwo\nthree");
    }

    #[test]
    fn a_new_line_keeps_the_indentation() {
        let mut t = text("    if x {}\nfn b() {\n    c\n}");
        cursor(&mut t, 0, 10);
        t.new_line();
        assert_eq!(all(&t), "    if x {\n        \n    }\nfn b() {\n    c\n}");
        assert_eq!(t.selection.head, Pos::new(1, 8));
        let mut t = text("\ta");
        cursor(&mut t, 0, 2);
        t.new_line();
        assert_eq!(all(&t), "\ta\n\t");
    }

    #[test]
    fn selected_lines_move_in_and_out() {
        let mut t = text("a {\n  b\n\n  c\n}");
        t.select(Pos::new(1, 1), Pos::new(4, 0));
        t.indent();
        assert_eq!(all(&t), "a {\n    b\n\n    c\n}");
        assert_eq!(t.selection.anchor, Pos::new(1, 3));
        t.outdent();
        t.outdent();
        assert_eq!(all(&t), "a {\nb\n\nc\n}");
        t.undo();
        t.undo();
        t.undo();
        assert_eq!(all(&t), "a {\n  b\n\n  c\n}");
    }

    #[test]
    fn the_cursor_moves_by_what_the_user_sees() {
        let mut t = text("e\u{301}👨‍👩‍👧x\nab\n\tlong");
        t.go(Move::Right, false);
        assert_eq!(t.selection.head.byte, 3);
        t.go(Move::Right, false);
        assert_eq!(t.selection.head.byte, 21);
        t.go(Move::Left, false);
        assert_eq!(t.selection.head.byte, 3);
        cursor(&mut t, 2, 5);
        t.go(Move::Lines(-1), false);
        assert_eq!(t.selection.head, Pos::new(1, 2));
        t.go(Move::Lines(1), false);
        assert_eq!(t.selection.head, Pos::new(2, 5));
    }

    #[test]
    fn words_and_line_ends() {
        let mut t = text("  let word = other_word;");
        t.go(Move::LineEnd, false);
        t.delete(Move::WordLeft);
        t.delete(Move::WordLeft);
        assert_eq!(all(&t), "  let word = ");
        t.go(Move::LineStart, false);
        assert_eq!(t.selection.head.byte, 2);
        t.go(Move::LineStart, false);
        assert_eq!(t.selection.head.byte, 0);
        assert_eq!(t.word_at(Pos::new(0, 7)), (Pos::new(0, 6), Pos::new(0, 10)));
        assert_eq!(
            t.word_at(Pos::new(0, 10)),
            (Pos::new(0, 6), Pos::new(0, 10))
        );
    }

    #[test]
    fn cut_without_a_selection_takes_the_line() {
        let mut t = text("a\nb\nc");
        cursor(&mut t, 1, 1);
        assert_eq!(t.cut(), "b\n");
        assert_eq!(all(&t), "a\nc");
        cursor(&mut t, 1, 0);
        assert_eq!(t.cut(), "c\n");
        assert_eq!(all(&t), "a");
    }

    #[test]
    fn all_matches_are_replaced_in_one_step() {
        let mut t = text("Foo foo\nxfoox");
        let found = t.find("foo", false);
        assert_eq!(found.len(), 3);
        assert_eq!(t.find("foo", true).len(), 2);
        t.replace_all(&found, "ba\nr");
        assert_eq!(all(&t), "ba\nr ba\nr\nxba\nrx");
        assert_eq!(t.selection.head, Pos::new(4, 1));
        t.undo();
        assert_eq!(all(&t), "Foo foo\nxfoox");
        t.redo();
        assert_eq!(all(&t), "ba\nr ba\nr\nxba\nrx");
    }
}
