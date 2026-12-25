//! Draws an open file. Only what is in view is drawn, so the size of the file does not matter.

use eayui_components::syntax_token_color;
use eayui_core::{
    div, text_mono, text_no_wrap, AccessRole, Accessible, Action, CursorStyle, EayTheme, NamedKey,
    NodeId, Rgba, ScrollId, UiArena,
};

use super::text::{column_of, Pos};
use super::{Document, Find};
use crate::app::Msg;

pub const LINE: f32 = 19.0;
pub const FONT: f32 = 13.0;
/// JetBrains Mono is 0.6 times as wide as its size.
pub const CELL: f32 = 7.8;
/// Between the line numbers and the text.
const GAP: f32 = 18.0;
/// Lines drawn above and below what is in view.
const MARGIN: usize = 4;

fn gutter(document: &Document) -> f32 {
    let digits = document.text.lines().len().to_string().len().max(3);
    digits as f32 * CELL + 14.0
}

fn sideways(scroll: ScrollId) -> ScrollId {
    scroll ^ 1
}

/// Line and column at a point in the editor, given as parts of its width and height.
pub fn place_at(
    document: &Document,
    arena_offset: (f32, f32),
    room: (f32, f32),
    at: (f32, f32),
) -> (usize, f32) {
    let x = at.0 * room.0 - gutter(document) - GAP + arena_offset.0;
    let y = at.1 * room.1 + arena_offset.1;
    ((y / LINE).max(0.0) as usize, (x / CELL).max(0.0))
}

pub fn offset(arena: &UiArena, scroll: ScrollId) -> (f32, f32) {
    (
        arena.scroll_offset_x(sideways(scroll)),
        arena.scroll_offset(scroll),
    )
}

/// Scrolls until the cursor is in view.
pub fn reveal(document: &Document, arena: &mut UiArena, scroll: ScrollId, room: (f32, f32)) {
    let line = document.text.selection.head.line as f32 * LINE;
    let shown = arena.scroll_offset(scroll);
    let far = !(shown - room.1..=shown + 2.0 * room.1).contains(&line);
    // A jump puts the line in the middle. Small steps only just show it.
    let wanted = if far {
        line - room.1 / 2.0
    } else {
        shown.clamp(
            (line + 2.0 * LINE - room.1).min(line),
            (line - LINE).max(0.0),
        )
    };
    if wanted != shown {
        arena.set_scroll_offset(scroll, wanted.max(0.0));
    }
    let (x, width) = (
        document.cursor_column() as f32 * CELL,
        room.0 - gutter(document) - GAP,
    );
    let shown = arena.scroll_offset_x(sideways(scroll));
    if x < shown || x + 4.0 * CELL > shown + width {
        let wanted = if x + 4.0 * CELL < width {
            0.0
        } else {
            x - width * 0.7
        };
        arena.set_scroll_offset_x(sideways(scroll), wanted.max(0.0));
    }
}

pub fn editor(
    document: &Document,
    find: &Find,
    arena: &mut UiArena,
    theme: &EayTheme,
    scroll: ScrollId,
    room: (f32, f32),
    focused: bool,
) -> NodeId {
    let c = &theme.colors;
    let lines = document.text.lines();
    let total = lines.len() as f32 * LINE;
    let gutter = gutter(document);
    // While it glides, all between where it is and where it goes is drawn.
    let (goal, shown) = (
        arena.scroll_offset(scroll),
        arena.visual_scroll_offset(scroll),
    );
    let per_view = (room.1 / LINE).ceil() as usize;
    let first = (goal.min(shown) / LINE) as usize;
    let last = (goal.max(shown) / LINE) as usize + per_view + MARGIN;
    let first = first
        .max(last.saturating_sub(4 * per_view))
        .saturating_sub(MARGIN);
    let rows = first.min(lines.len())..last.min(lines.len());
    let side = arena.scroll_offset_x(sideways(scroll));
    let columns = (side / CELL) as usize..((side + room.0) / CELL) as usize + 2;

    let head = document.text.selection.head;
    let mut numbers = Vec::new();
    let mut parts = Vec::new();
    let place = |x: f32, row: usize, width: f32| {
        div()
            .absolute()
            .inset(Some(row as f32 * LINE), None, None, Some(x))
            .w(width)
            .h(LINE)
    };
    if focused && rows.contains(&head.line) && document.text.selection.is_empty() {
        let line = place(0.0, head.line, 40_000.0);
        parts.push(line.bg(c.hover.with_alpha(0.5)).build(arena));
    }
    let mut mark = |arena: &mut UiArena, start: Pos, end: Pos, color: Rgba, breaks: bool| {
        let first = start.line.max(rows.start);
        let shown = lines.iter().enumerate().take(rows.end.min(end.line + 1));
        for (row, line) in shown.skip(first) {
            let from = if row == start.line {
                column_of(line, start.byte)
            } else {
                0
            };
            let to = if row == end.line {
                column_of(line, end.byte)
            } else {
                // The end of the line is selected as well.
                column_of(line, line.len()) + usize::from(breaks)
            };
            let from = from.max(columns.start.saturating_sub(1));
            let to = to.min(columns.end + 1);
            if from < to {
                let width = (to - from) as f32 * CELL;
                let rect = place(from as f32 * CELL, row, width).bg(color);
                parts.push(rect.build(arena));
            }
        }
    };
    if find.open {
        let from = find.found.partition_point(|m| m.0.line < rows.start);
        let to = find.found.partition_point(|m| m.0.line < rows.end);
        for (start, end) in &find.found[from..to] {
            mark(arena, *start, *end, c.warning.with_alpha(0.28), false);
        }
    }
    let selection = document.text.selection;
    if !selection.is_empty() {
        let color = c.accent.with_alpha(if focused { 0.32 } else { 0.2 });
        mark(arena, selection.start(), selection.end(), color, true);
    }
    for (row, pieces) in rows
        .clone()
        .zip(document.pieces(rows.clone(), columns.clone()))
    {
        let color = if row == head.line {
            c.text_secondary
        } else {
            c.text_muted.with_alpha(0.7)
        };
        let number = place(0.0, row, gutter).row().items_center().justify_end();
        let label = text_mono(arena, (row + 1).to_string(), color, FONT - 1.0);
        let label = text_no_wrap(arena, label);
        numbers.push(number.child(label).build(arena));
        for piece in pieces {
            let color = syntax_token_color(theme, piece.kind);
            let label = text_mono(arena, piece.text, color, FONT);
            let label = text_no_wrap(arena, label);
            let cell = place(piece.column as f32 * CELL, row, piece.width as f32 * CELL);
            parts.push(cell.row().items_center().child(label).build(arena));
        }
    }
    if focused && document.read_only.is_none() && rows.contains(&head.line) {
        let x = document.cursor_column() as f32 * CELL;
        parts.push(place(x, head.line, 2.0).bg(c.accent).build(arena));
    }

    let width = (document.columns as f32 + 8.0) * CELL;
    let canvas = div()
        .w(width.max(room.0 - gutter - GAP))
        .h(total)
        .shrink_0()
        .children(parts)
        .build(arena);
    let code = div()
        .row()
        .grow(1.0)
        .min_w(0.0)
        .h(total)
        .scroll_x(sideways(scroll))
        .child(canvas)
        .build(arena);
    let numbers = div()
        .w(gutter)
        .h(total)
        .shrink_0()
        .children(numbers)
        .build(arena);
    let space = div().w(GAP).shrink_0().build(arena);
    // Room below the last line, so that it does not stick to the edge.
    let all = div()
        .row()
        .w_full()
        .h(total + LINE)
        .shrink_0()
        .children([numbers, space, code])
        .build(arena);

    let id = |msg| Action::from(msg).id();
    if document.read_only.is_none() {
        // Without these, eayui uses Tab to move the focus.
        let (tab, back) = (id(Msg::EditorTab), id(Msg::EditorBackTab));
        arena.bind_focus_key(id(Msg::FocusEditor), NamedKey::Tab, tab);
        arena.bind_shift_alternate(tab, back);
    }
    div()
        .col()
        .w(room.0)
        .h(room.1)
        .shrink_0()
        .scroll_y(scroll)
        .cursor(CursorStyle::Text)
        .accessible(
            Accessible::new(AccessRole::MultilineTextInput, "Editor")
                .value(lines.get(head.line).map_or("", String::as_str))
                .disabled(document.read_only.is_some()),
        )
        .tab_stop(false)
        .on_click(Msg::FocusEditor)
        .on_drag(Msg::EditorPointer)
        .child(all)
        .build(arena)
}
