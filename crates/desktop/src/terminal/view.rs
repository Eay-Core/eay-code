//! Draws a terminal.

use alacritty_terminal::vte::ansi::CursorShape;
use eayui_core::{
    div, text_mono, text_no_wrap, AccessRole, Accessible, Action, CursorStyle, NamedKey, NodeId,
    UiArena,
};

use super::{Session, CELL, FONT, PAD};
use crate::app::Msg;
use crate::commands::Panel;

pub fn terminal(session: &Session, arena: &mut UiArena, panel: Panel, room: (f32, f32)) -> NodeId {
    let (columns, rows) = (session.size.0 as f32, session.size.1 as f32);
    let place = |column: usize, row: usize, width: usize| {
        div()
            .absolute()
            .inset(
                Some(row as f32 * CELL.1),
                None,
                None,
                Some(column as f32 * CELL.0),
            )
            .w(width as f32 * CELL.0)
            .h(CELL.1)
    };
    let mut parts = Vec::new();
    let screen = &session.screen;
    for (at, row) in screen.rows.iter().enumerate() {
        for &(column, width, color) in &row.backs {
            parts.push(place(column, at, width).bg(color).build(arena));
        }
    }
    if let Some(cursor) = screen.cursor {
        let color = session.palette.cursor;
        let (column, row) = (cursor.column, cursor.row);
        parts.push(match cursor.shape {
            CursorShape::HollowBlock => {
                let cell = place(column, row, cursor.width);
                cell.border(1.0, color).build(arena)
            }
            CursorShape::Beam => place(column, row, 1).w(2.0).bg(color).build(arena),
            CursorShape::Underline => {
                let cell = place(column, row, cursor.width);
                cell.border_bottom(2.0, color).build(arena)
            }
            _ => place(column, row, cursor.width).bg(color).build(arena),
        });
    }
    for (at, row) in screen.rows.iter().enumerate() {
        for run in &row.runs {
            let node = text_mono(arena, run.text.as_str(), run.color, FONT);
            let node = text_no_wrap(arena, node);
            let mut cells = place(run.column, at, run.width)
                .row()
                .items_center()
                .child(node);
            if run.underline {
                cells = cells.border_bottom(1.0, run.color);
            }
            parts.push(cells.build(arena));
            if run.strikeout {
                let line = place(run.column, at, run.width).row().items_center();
                let ink = div().w_full().h(1.0).bg(run.color).build(arena);
                parts.push(line.child(ink).build(arena));
            }
        }
    }
    for link in &screen.links {
        let line = place(link.columns.start, link.row, link.columns.len());
        let color = session.palette.text.with_alpha(0.45);
        parts.push(line.border_bottom(1.0, color).build(arena));
    }
    let focus = Msg::FocusTerminal(panel);
    let text = div()
        .absolute()
        .inset(Some(PAD), None, None, Some(PAD))
        .w(columns * CELL.0)
        .h(rows * CELL.1)
        .clip()
        .cursor(CursorStyle::Text)
        .accessible(Accessible::new(AccessRole::Region, session.name()))
        .tab_stop(false)
        .on_click(focus.clone())
        .on_drag(Msg::Pointer(panel))
        .children(parts)
        .build(arena);
    // Without these, eayui uses Tab to move the focus and the shell cannot complete names.
    let id = |msg| Action::from(msg).id();
    let (tab, back) = (id(Msg::TabKey(panel)), id(Msg::BackTabKey(panel)));
    arena.bind_focus_key(id(focus), NamedKey::Tab, tab);
    arena.bind_shift_alternate(tab, back);

    let filler = div()
        .w(1.0)
        .h(room.1 + session.scroll_room())
        .shrink_0()
        .build(arena);
    // Programs that handle the wheel have no scroll bar: it is moved out of sight.
    let right = if session.scroll.by_program {
        -40.0
    } else {
        0.0
    };
    let wheel = div()
        .absolute()
        .inset(Some(0.0), Some(right), Some(0.0), Some(0.0))
        .col()
        .scroll_y(session.scroll_id())
        .child(filler)
        .build(arena);
    div()
        .w(room.0)
        .h(room.1)
        .shrink_0()
        .clip()
        .bg(session.palette.back)
        .children([wheel, text])
        .build(arena)
}
