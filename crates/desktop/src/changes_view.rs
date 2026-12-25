//! How the changed files and the diff look.

use eayui_components::{Button, ButtonSize, ButtonVariant, IconKind, TextArea};
use eayui_core::{
    div, text, text_medium, text_mono, text_no_wrap, AccessRole, Accessible, CursorStyle, EayTheme,
    NodeId, Rgba, ScrollId, UiArena,
};

use crate::app::{DesktopApp, Focus, Msg};
use crate::changes::{can_discard, Diff, Row};
use crate::commands::Command;
use crate::editor::view::{CELL, FONT, LINE};
use crate::git::{FileChange, Kind, LineKind};
use crate::view::{bar, hint, line_text, rows, small_button, tree_height, BAR, ROW};

pub const LIST_SCROLL: ScrollId = 7;
pub const DIFF_SCROLL: ScrollId = 8;
const SIDE_SCROLL: ScrollId = 9;
pub const MESSAGE_FIELD: u64 = 4;
/// Height of the message and the button to commit.
const COMMIT: f32 = 122.0;
const NUMBER: f32 = 46.0;

pub fn list_height(window: f32) -> f32 {
    (tree_height(window) - COMMIT).max(ROW)
}

fn kind_color(theme: &EayTheme, kind: Kind) -> Rgba {
    let c = &theme.colors;
    match kind {
        Kind::Added | Kind::New => c.success,
        Kind::Deleted | Kind::Conflict => c.danger,
        Kind::Modified | Kind::Renamed => c.warning,
    }
}

pub fn panel(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> Vec<NodeId> {
    let changes = &app.changes;
    if changes.status.is_none() {
        let message = "This folder is not in a git repository.";
        return vec![hint(arena, theme, message)];
    }
    let staged = changes.all(true).len();
    let message = TextArea::new(changes.message.as_str())
        .placeholder("Message for the commit")
        .min_rows(2)
        .field_id(MESSAGE_FIELD)
        .build(arena, theme);
    let message = div().row().w_full().h(74.0).clip().child(message);
    let message = message.build(arena);
    let label = match staged {
        0 => "Commit".to_string(),
        1 => "Commit 1 file".to_string(),
        count => format!("Commit {count} files"),
    };
    let commit = Button::new(label)
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Xs)
        .disabled(staged == 0 || changes.message.trim().is_empty())
        .on_click(Msg::Run(Command::Commit))
        .build(arena, theme);
    let commit = div().row().w_full().child(commit).build(arena);
    let form = div()
        .col()
        .w_full()
        .h(COMMIT)
        .shrink_0()
        .clip()
        .gap(6.0)
        .p(8.0)
        .border_bottom(1.0, theme.colors.border)
        .children([message, commit])
        .build(arena);
    let all = changes.rows();
    if all.is_empty() {
        let empty = hint(arena, theme, "No changes.");
        return vec![form, empty];
    }
    let selected = changes.selected_index();
    let list = rows(
        arena,
        LIST_SCROLL,
        all.len(),
        ROW,
        list_height(arena.viewport_height),
        |arena, index| match &all[index] {
            Row::Head { staged, count } => head(arena, theme, *staged, *count),
            Row::File(entry) => {
                let selected = selected == Some(index);
                file(arena, theme, entry, selected, app.focus == Focus::Changes)
            }
        },
    );
    let list = div()
        .col()
        .w_full()
        .accessible(Accessible::new(AccessRole::List, "Changes"))
        .child(list)
        .build(arena);
    vec![form, list]
}

fn icon(
    arena: &mut UiArena,
    theme: &EayTheme,
    icon: IconKind,
    label: String,
    message: Msg,
) -> NodeId {
    let button = Button::new("")
        .a11y_label(label)
        .leading_icon(icon)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .on_click(message)
        .build(arena, theme);
    div().row().shrink_0().child(button).build(arena)
}

fn head(arena: &mut UiArena, theme: &EayTheme, staged: bool, count: usize) -> NodeId {
    let c = &theme.colors;
    let title = if staged { "Staged" } else { "Changes" };
    let title = format!("{title} ({count})");
    let title = text_medium(arena, title, c.text_secondary, theme.type_scale.caption);
    let mut children = vec![line_text(arena, title)];
    let mut button = |kind, label: &str, command| {
        children.push(icon(arena, theme, kind, label.into(), Msg::Run(command)));
    };
    if staged {
        button(IconKind::Minus, "Unstage all", Command::UnstageAll);
    } else {
        button(IconKind::Undo, "Discard all changes", Command::DiscardAll);
        button(IconKind::Plus, "Stage all", Command::StageAll);
    }
    div()
        .row()
        .w_full()
        .h(ROW)
        .shrink_0()
        .items_center()
        .gap(6.0)
        .pl(12.0)
        .pr(12.0)
        .children(children)
        .build(arena)
}

fn file(
    arena: &mut UiArena,
    theme: &EayTheme,
    entry: &FileChange,
    selected: bool,
    focused: bool,
) -> NodeId {
    let c = &theme.colors;
    let (folder, name) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
    let letter = text_mono(
        arena,
        entry.kind.letter(),
        kind_color(theme, entry.kind),
        12.0,
    );
    let letter = div().row().w(12.0).shrink_0().child(letter).build(arena);
    let label = text(arena, name, c.text, theme.type_scale.small);
    let label = text_no_wrap(arena, label);
    let label = div().row().shrink_0().child(label).build(arena);
    let detail = match &entry.from {
        Some(from) => format!("from {from}"),
        None => folder.to_string(),
    };
    let detail = text(arena, detail, c.text_muted, theme.type_scale.caption);
    let detail = line_text(arena, detail);
    let names = div()
        .row()
        .grow(1.0)
        .min_w(0.0)
        .clip()
        .items_center()
        .gap(8.0)
        .children([label, detail])
        .build(arena);
    let mut children = vec![letter, names];
    if can_discard(entry) {
        let message = Msg::Discard(entry.clone());
        let label = format!("Discard changes to {name}");
        children.push(icon(arena, theme, IconKind::Undo, label, message));
    }
    let (kind, label) = if entry.staged {
        (IconKind::Minus, format!("Unstage {name}"))
    } else {
        (IconKind::Plus, format!("Stage {name}"))
    };
    let message = Msg::Stage(entry.clone());
    children.push(icon(arena, theme, kind, label, message));
    let line = div()
        .row()
        .w_full()
        .h(ROW)
        .shrink_0()
        .items_center()
        .gap(6.0)
        .pl(12.0)
        .pr(12.0)
        .cursor(CursorStyle::Pointer)
        .accessible(
            Accessible::new(
                AccessRole::ListItem,
                format!("{}, {}", entry.path, entry.kind.name()),
            )
            .selected(selected),
        )
        .tab_stop(false)
        .on_click(Msg::Change(entry.clone()))
        .children(children);
    let line = match (selected, focused) {
        (true, true) => line.bg(c.accent.with_alpha(0.18)),
        (true, false) => line.bg(c.elevated),
        _ => line.hover_bg(c.hover),
    };
    line.build(arena)
}

/// Height that the lines of the diff have.
pub fn diff_height(editor_height: f32) -> f32 {
    (editor_height - BAR).max(0.0)
}

pub fn diff(
    diff: &Diff,
    arena: &mut UiArena,
    theme: &EayTheme,
    width: f32,
    editor_height: f32,
) -> NodeId {
    let c = &theme.colors;
    let entry = &diff.entry;
    let side = if entry.staged { ", staged" } else { "" };
    let about = format!("{} ({}{side})", entry.path, entry.kind.name());
    let about = text(arena, about, c.text_secondary, theme.type_scale.small);
    let mut children = vec![line_text(arena, about)];
    let mut button = |label: &str, message| {
        let ghost = ButtonVariant::Ghost;
        children.push(small_button(arena, theme, label, ghost, message));
    };
    if can_discard(entry) {
        button("Discard", Msg::Discard(entry.clone()));
    }
    let stage = if entry.staged { "Unstage" } else { "Stage" };
    button(stage, Msg::Stage(entry.clone()));
    if entry.kind != Kind::Deleted {
        button("Open file", Msg::OpenChanged(entry.clone()));
    }
    let head = bar(arena, theme, children);
    let body = match &diff.lines {
        None => hint(arena, theme, "Loading…"),
        Some(Err(error)) => hint(arena, theme, error),
        Some(Ok(lines)) if lines.is_empty() => hint(arena, theme, "The file is empty."),
        Some(Ok(lines)) => {
            let content = (2.0 * NUMBER + (diff.columns + 6) as f32 * CELL).max(width);
            let height = diff_height(editor_height);
            let list = rows(
                arena,
                DIFF_SCROLL,
                lines.len(),
                LINE,
                height,
                |arena, index| {
                    let line = &lines[index];
                    let (mark, color, bg) = match line.kind {
                        LineKind::Same => (" ", c.text, None),
                        LineKind::Added => ("+", c.text, Some(c.success.with_alpha(0.16))),
                        LineKind::Removed => ("-", c.text, Some(c.danger.with_alpha(0.16))),
                        LineKind::Note => (" ", c.accent, Some(c.surface)),
                    };
                    let number = |arena: &mut UiArena, number: Option<usize>| {
                        let label = number.map(|n| n.to_string()).unwrap_or_default();
                        let label = text_mono(arena, label, c.text_muted, FONT - 1.0);
                        div()
                            .row()
                            .w(NUMBER)
                            .shrink_0()
                            .justify_end()
                            .child(label)
                            .build(arena)
                    };
                    let numbers = [number(arena, line.old), number(arena, line.new)];
                    let code = text_mono(arena, format!("{mark} {}", line.text), color, FONT);
                    let code = text_no_wrap(arena, code);
                    let code = div().row().pl(14.0).child(code).build(arena);
                    let mut row = div()
                        .row()
                        .w_full()
                        .h(LINE)
                        .shrink_0()
                        .items_center()
                        .children(numbers.into_iter().chain([code]));
                    if let Some(bg) = bg {
                        row = row.bg(bg);
                    }
                    row.build(arena)
                },
            );
            let list = div().col().w(content).shrink_0().child(list).build(arena);
            div()
                .row()
                .w_full()
                .h(height)
                .shrink_0()
                .scroll_x(SIDE_SCROLL)
                .child(list)
                .build(arena)
        }
    };
    div()
        .col()
        .w_full()
        .h(editor_height)
        .children([head, body])
        .build(arena)
}
