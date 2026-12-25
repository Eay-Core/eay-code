//! How the main window looks. Nothing here changes the state or touches the disk.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use eayui_components::{
    compute_virtual_window, Button, ButtonSize, ButtonVariant, Icon, IconKind, TextInput,
};
use eayui_core::{
    div, text, text_medium, text_mono, text_no_wrap, text_semibold, AccessRole, Accessible,
    CursorStyle, EayTheme, NodeId, ScrollId, UiArena,
};

use crate::agents::Agent;
use crate::app::{Content, DesktopApp, Focus, Msg};
use crate::commands::{shortcut, Command, Panel};
use crate::overlay::{Dialog, Overlay, Palette, PaletteKind};
use crate::terminal::{self, Life};
use crate::tree::{Row, RowKind};

/// Height of a row in the file tree.
pub const ROW: f32 = 24.0;
/// Height of a line of text in an open file.
pub const LINE: f32 = 19.0;
/// Height of a line in the palette.
pub const PICK: f32 = 32.0;
pub const TREE_SCROLL: ScrollId = 1;
pub const PICKS_SCROLL: ScrollId = 2;
const TABS_SCROLL: ScrollId = 3;
const AGENTS_SCROLL: ScrollId = 6;
/// The text field of the palette and the dialogs.
pub const FIELD: u64 = 1;

pub const MIN_PANEL: f32 = 120.0;
pub const MAX_PANEL: f32 = 1600.0;
const MIN_EDITOR: (f32, f32) = (220.0, 120.0);
const HEADER: f32 = 34.0;
const STATUS: f32 = 26.0;
const LINE_GRIP: f32 = 5.0;

pub fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Where the text of `path` is scrolled to. Every file keeps its own position.
pub fn editor_scroll(path: &Path) -> ScrollId {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish() | 1 << 63
}

pub fn tree_height(window: f32) -> f32 {
    (window - STATUS - HEADER).max(ROW)
}

/// Height of the list in the palette.
pub fn picks_height(count: usize, window: f32) -> f32 {
    let room = (window - 170.0).clamp(PICK * 2.0, PICK * 11.0);
    (count.max(2) as f32 * PICK).min(room)
}

/// Sizes that fit the window. The editor always keeps some room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizes {
    files: f32,
    agents: f32,
    terminal: f32,
    pub editor_height: f32,
    pub editor_width: f32,
    /// From the top of the window to the status bar.
    height: f32,
}

impl Sizes {
    pub fn of(app: &DesktopApp, window: (f32, f32)) -> Self {
        let wanted = |panel| {
            let state = app.panel(panel);
            state.open.then_some(state.size)
        };
        Self::fit(
            window,
            wanted(Panel::Files),
            wanted(Panel::Agents),
            wanted(Panel::Terminal),
        )
    }

    /// `None` is a closed panel. When there is not enough room, the agents shrink first.
    fn fit(
        window: (f32, f32),
        files: Option<f32>,
        agents: Option<f32>,
        terminal: Option<f32>,
    ) -> Self {
        let grip = |panel: Option<f32>| if panel.is_some() { LINE_GRIP } else { 0.0 };
        let size = |panel: Option<f32>| panel.map_or(0.0, |s| s.clamp(MIN_PANEL, MAX_PANEL));
        let room = (window.0 - MIN_EDITOR.0 - grip(files) - grip(agents)).max(0.0);
        let least = |panel: Option<f32>| if panel.is_some() { MIN_PANEL } else { 0.0 };
        let files_size = size(files).min((room - least(agents)).max(least(files)));
        let agents_size = size(agents).min((room - files_size).max(least(agents)));
        let below = (window.1 - STATUS - HEADER - grip(terminal)).max(0.0);
        let terminal_size = size(terminal).min((below - MIN_EDITOR.1).max(least(terminal)));
        Self {
            files: files_size,
            agents: agents_size,
            terminal: terminal_size,
            editor_height: (below - terminal_size).max(0.0),
            editor_width: (window.0 - files_size - agents_size - grip(files) - grip(agents))
                .max(0.0),
            height: (window.1 - STATUS).max(0.0),
        }
    }

    /// Width and height that a terminal has in `panel`.
    pub fn terminal_room(self, panel: Panel) -> (f32, f32) {
        let (width, height) = match panel {
            Panel::Agents => (self.agents, self.height),
            _ => (self.editor_width, self.terminal),
        };
        (width, (height - HEADER).max(0.0))
    }

    pub fn get(self, panel: Panel) -> f32 {
        match panel {
            Panel::Files => self.files,
            Panel::Agents => self.agents,
            Panel::Terminal => self.terminal,
        }
    }
}

pub fn window(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let sizes = Sizes::of(app, (arena.viewport_width, arena.viewport_height));
    let mut columns = Vec::new();
    if app.panel(Panel::Files).open {
        columns.push(files_panel(app, arena, theme, sizes.files));
        columns.push(grip(arena, theme, Panel::Files));
    }
    columns.push(middle(app, arena, theme, sizes));
    if app.panel(Panel::Agents).open {
        columns.push(grip(arena, theme, Panel::Agents));
        let head = sessions_header(app, arena, theme, Panel::Agents);
        let body = match app.agent_runs.current() {
            Some(session) if !app.choosing_agent => {
                let room = sizes.terminal_room(Panel::Agents);
                terminal::view::terminal(session, arena, Panel::Agents, room)
            }
            _ => agent_list(app, arena, theme),
        };
        columns.push(
            div()
                .col()
                .w(sizes.agents)
                .h_full()
                .shrink_0()
                .clip()
                .bg(theme.colors.surface)
                .children([head, body])
                .build(arena),
        );
    }
    let body = div()
        .row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .children(columns)
        .build(arena);
    let status = status_bar(app, arena, theme);
    let mut layers = vec![body, status];
    match &app.overlay {
        Overlay::None => {}
        Overlay::Palette(palette) => layers.push(palette_view(palette, arena, theme)),
        Overlay::Dialog(dialog) => layers.push(dialog_view(dialog, arena, theme)),
    }
    div()
        .col()
        .w_full()
        .h_full()
        .bg(theme.colors.canvas)
        .children(layers)
        .build(arena)
}

/// A scrolling list that builds only the rows in view.
fn rows(
    arena: &mut UiArena,
    scroll: ScrollId,
    count: usize,
    row_height: f32,
    height: f32,
    mut row: impl FnMut(&mut UiArena, usize) -> NodeId,
) -> NodeId {
    let in_view =
        |y: f32| compute_virtual_window(count, row_height, 0.0, height, y, 4).visible_range;
    // While it glides, the list is drawn between these two positions.
    let (goal, shown) = (
        arena.scroll_offset(scroll),
        arena.visual_scroll_offset(scroll),
    );
    let (first, second) = (in_view(goal.min(shown)), in_view(goal.max(shown)));
    let (first, second) = if second.start <= first.end {
        (first.start..second.end.max(first.end), 0..0)
    } else {
        (first, second)
    };
    let gap = |arena: &mut UiArena, rows: usize| {
        div().h(rows as f32 * row_height).shrink_0().build(arena)
    };
    let mut children = Vec::new();
    let mut at = 0;
    for range in [first, second] {
        if range.is_empty() {
            continue;
        }
        children.push(gap(arena, range.start - at));
        at = range.end;
        for index in range {
            children.push(row(arena, index));
        }
    }
    children.push(gap(arena, count - at));
    div()
        .col()
        .w_full()
        .h(height)
        .shrink_0()
        .scroll_y(scroll)
        .children(children)
        .build(arena)
}

fn line_text(arena: &mut UiArena, node: NodeId) -> NodeId {
    let node = text_no_wrap(arena, node);
    div()
        .row()
        .grow(1.0)
        .min_w(0.0)
        .clip()
        .child(node)
        .build(arena)
}

fn icon_button(
    arena: &mut UiArena,
    theme: &EayTheme,
    icon: IconKind,
    label: &str,
    command: Command,
) -> NodeId {
    let label = match shortcut(command) {
        Some(keys) => format!("{label} ({keys})"),
        None => label.to_string(),
    };
    Button::new("")
        .a11y_label(label)
        .leading_icon(icon)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .on_click(Msg::Run(command))
        .build(arena, theme)
}

fn header(arena: &mut UiArena, theme: &EayTheme, title: &str, buttons: Vec<NodeId>) -> NodeId {
    let c = &theme.colors;
    let title = text_medium(arena, title, c.text_secondary, theme.type_scale.small);
    let title = line_text(arena, title);
    div()
        .row()
        .w_full()
        .h(HEADER)
        .shrink_0()
        .items_center()
        .gap(2.0)
        .pl(12.0)
        .pr(6.0)
        .border_bottom(1.0, c.border)
        .children(std::iter::once(title).chain(buttons))
        .build(arena)
}

fn hint(arena: &mut UiArena, theme: &EayTheme, message: &str) -> NodeId {
    let message = text(
        arena,
        message,
        theme.colors.text_muted,
        theme.type_scale.small,
    );
    div()
        .col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .p(16.0)
        .child(message)
        .build(arena)
}

/// The line between a panel and the editor. Dragging it changes the size of the panel.
fn grip(arena: &mut UiArena, theme: &EayTheme, panel: Panel) -> NodeId {
    let c = &theme.colors;
    let dragged = arena.dragging(Msg::Resize(panel)).is_some();
    let color = if dragged { c.accent } else { c.border };
    let line = div().bg(color);
    let (line, area, cursor) = match panel {
        Panel::Terminal => (
            line.w_full().h(1.0),
            div().col().w_full().h(LINE_GRIP),
            CursorStyle::RowResize,
        ),
        _ => (
            line.w(1.0).h_full(),
            div().row().h_full().w(LINE_GRIP),
            CursorStyle::ColResize,
        ),
    };
    let line = line.build(arena);
    area.shrink_0()
        .justify_center()
        .hover_bg(c.accent.with_alpha(0.25))
        .cursor(cursor)
        .on_drag(Msg::Resize(panel))
        .child(line)
        .build(arena)
}

fn files_panel(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme, width: f32) -> NodeId {
    let buttons = vec![
        icon_button(arena, theme, IconKind::Plus, "New file", Command::NewFile),
        icon_button(
            arena,
            theme,
            IconKind::Folder,
            "New folder",
            Command::NewFolder,
        ),
        icon_button(
            arena,
            theme,
            IconKind::RefreshCw,
            "Refresh files",
            Command::Refresh,
        ),
    ];
    let head = header(arena, theme, &name_of(app.root()), buttons);
    let selected = app.tree.selected_index();
    let tree = app.tree.rows();
    let list = rows(
        arena,
        TREE_SCROLL,
        tree.len(),
        ROW,
        tree_height(arena.viewport_height),
        |arena, index| {
            let is_selected = selected == Some(index);
            tree_row(
                arena,
                theme,
                &tree[index],
                is_selected,
                app.focus == Focus::Files,
            )
        },
    );
    let list = div()
        .col()
        .w_full()
        .accessible(Accessible::new(AccessRole::Tree, "Files"))
        .child(list)
        .build(arena);
    div()
        .col()
        .w(width)
        .h_full()
        .shrink_0()
        .clip()
        .bg(theme.colors.surface)
        .children([head, list])
        .build(arena)
}

fn tree_row(
    arena: &mut UiArena,
    theme: &EayTheme,
    row: &Row,
    selected: bool,
    focused: bool,
) -> NodeId {
    let c = &theme.colors;
    let muted = c.text_muted.with_alpha(0.55);
    let color = match row.kind {
        _ if row.ignored => muted,
        RowKind::Note => c.text_muted,
        _ => c.text,
    };
    let icon_color = if row.ignored { muted } else { c.text_muted };
    let mut children = Vec::new();
    let (chevron, icon) = match row.kind {
        RowKind::Folder { open: true } => (Some(IconKind::ChevronDown), Some(IconKind::Folder)),
        RowKind::Folder { open: false } => (Some(IconKind::ChevronRight), Some(IconKind::Folder)),
        RowKind::File => (None, Some(IconKind::File)),
        RowKind::Note => (None, None),
    };
    let chevron = chevron.map(|kind| {
        Icon::new(kind)
            .size(12.0)
            .color(icon_color)
            .build(arena, theme)
    });
    children.push(
        div()
            .row()
            .w(12.0)
            .shrink_0()
            .children(chevron)
            .build(arena),
    );
    children.extend(icon.map(|kind| {
        Icon::new(kind)
            .size(14.0)
            .color(icon_color)
            .build(arena, theme)
    }));
    let name = text(arena, row.name.as_str(), color, theme.type_scale.small);
    children.push(line_text(arena, name));
    let mut line = div()
        .row()
        .w_full()
        .h(ROW)
        .shrink_0()
        .items_center()
        .gap(6.0)
        .pl(8.0 + row.depth as f32 * 14.0)
        .pr(8.0)
        .children(children);
    if row.kind != RowKind::Note {
        if selected {
            line = line.bg(if focused {
                c.accent.with_alpha(0.18)
            } else {
                c.elevated
            });
        } else {
            line = line.hover_bg(c.hover);
        }
        line = line
            .cursor(CursorStyle::Pointer)
            .accessible(Accessible::new(AccessRole::TreeItem, row.name.as_str()).selected(selected))
            // The arrow keys move between rows, so Tab goes past the tree.
            .tab_stop(false)
            .on_click(Msg::Row(row.path.clone()))
            .on_context_menu(Msg::RowMenu(row.path.clone()));
    }
    line.build(arena)
}

fn middle(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme, sizes: Sizes) -> NodeId {
    let mut parts = vec![
        tab_strip(app, arena, theme),
        editor(app, arena, theme, sizes),
    ];
    if app.panel(Panel::Terminal).open {
        parts.push(grip(arena, theme, Panel::Terminal));
        let head = sessions_header(app, arena, theme, Panel::Terminal);
        let body = match app.shells.current() {
            Some(session) => {
                let room = sizes.terminal_room(Panel::Terminal);
                terminal::view::terminal(session, arena, Panel::Terminal, room)
            }
            None => {
                let start = Button::new("Open a terminal")
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_click(Msg::Run(Command::NewTerminal))
                    .build(arena, theme);
                centered(arena, vec![start])
            }
        };
        parts.push(
            div()
                .col()
                .w_full()
                .h(sizes.terminal)
                .shrink_0()
                .clip()
                .bg(theme.colors.surface)
                .children([head, body])
                .build(arena),
        );
    }
    div()
        .col()
        .grow(1.0)
        .basis_0()
        .min_w(0.0)
        .h_full()
        .children(parts)
        .build(arena)
}

struct TabLabel {
    name: String,
    active: bool,
    open: Msg,
    close: Msg,
}

fn tabs(
    arena: &mut UiArena,
    theme: &EayTheme,
    scroll: ScrollId,
    labels: impl IntoIterator<Item = TabLabel>,
) -> NodeId {
    let c = &theme.colors;
    let mut tabs = Vec::new();
    for tab in labels {
        let color = if tab.active { c.text } else { c.text_muted };
        // Titles that programs set can be long.
        let mut short: String = tab.name.chars().take(40).collect();
        if short.len() < tab.name.len() {
            short.push('…');
        }
        let label = text(arena, short, color, theme.type_scale.small);
        let label = text_no_wrap(arena, label);
        let cross = Icon::new(IconKind::Close)
            .size(11.0)
            .color(c.text_muted)
            .build(arena, theme);
        let close = div()
            .row()
            .w(18.0)
            .h(18.0)
            .shrink_0()
            .items_center()
            .justify_center()
            .rounded(theme.radius.sm)
            .hover_bg(c.hover)
            .accessible(Accessible::new(
                AccessRole::Button,
                format!("Close {}", tab.name),
            ))
            .on_click(tab.close)
            .child(cross)
            .build(arena);
        let line = if tab.active {
            c.accent
        } else {
            c.accent.with_alpha(0.0)
        };
        tabs.push(
            div()
                .row()
                .h_full()
                .shrink_0()
                .items_center()
                .gap(6.0)
                .pl(12.0)
                .pr(6.0)
                .bg(if tab.active { c.canvas } else { c.surface })
                .hover_bg(c.hover)
                .border_bottom(2.0, line)
                .cursor(CursorStyle::Pointer)
                .accessible(Accessible::new(AccessRole::Tab, tab.name).selected(tab.active))
                .on_click(tab.open)
                .children([label, close])
                .build(arena),
        );
    }
    div()
        .row()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll_x(scroll)
        .children(tabs)
        .build(arena)
}

fn tab_bar(arena: &mut UiArena, theme: &EayTheme, children: Vec<NodeId>) -> NodeId {
    div()
        .row()
        .w_full()
        .h(HEADER)
        .shrink_0()
        .items_center()
        .bg(theme.colors.surface)
        .border_bottom(1.0, theme.colors.border)
        .children(children)
        .build(arena)
}

fn tab_strip(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let labels = app.tabs.iter().enumerate().map(|(index, tab)| TabLabel {
        name: tab.name(),
        active: index == app.active,
        open: Msg::Tab(index),
        close: Msg::CloseTab(index),
    });
    let tabs = tabs(arena, theme, TABS_SCROLL, labels);
    tab_bar(arena, theme, vec![tabs])
}

/// The tabs of the terminals or agents, or the name of the panel while there are none.
fn sessions_header(
    app: &DesktopApp,
    arena: &mut UiArena,
    theme: &EayTheme,
    panel: Panel,
) -> NodeId {
    let group = app.group(panel);
    let (title, scroll, add, message) = match panel {
        Panel::Agents => ("Agents", 5, "New agent", Msg::ChooseAgent),
        _ => (
            "Terminal",
            4,
            "New terminal",
            Msg::Run(Command::NewTerminal),
        ),
    };
    if group.sessions.is_empty() {
        return header(arena, theme, title, vec![]);
    }
    let choosing = panel == Panel::Agents && app.choosing_agent;
    let labels = group.sessions.iter().enumerate().map(|(index, session)| {
        let ended = matches!(session.life, Life::Failed(_));
        TabLabel {
            name: format!("{}{}", session.name(), if ended { " (ended)" } else { "" }),
            active: index == group.active && !choosing,
            open: Msg::PanelTab(panel, index),
            close: Msg::ClosePanelTab(panel, index),
        }
    });
    let tabs = tabs(arena, theme, scroll, labels);
    let add = Button::new("")
        .a11y_label(add)
        .leading_icon(IconKind::Plus)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .on_click(message)
        .build(arena, theme);
    let add = div().row().shrink_0().px(4.0).child(add).build(arena);
    tab_bar(arena, theme, vec![tabs, add])
}

fn centered(arena: &mut UiArena, children: Vec<NodeId>) -> NodeId {
    div()
        .col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .p(16.0)
        .children(children)
        .build(arena)
}

/// The agents, each with a way to start it or to install it.
fn agent_list(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let c = &theme.colors;
    let Some(found) = &app.found_agents else {
        return hint(arena, theme, "Looking for agents…");
    };
    let button = |arena: &mut UiArena, label: &str, variant, message| {
        Button::new(label)
            .variant(variant)
            .size(ButtonSize::Sm)
            .on_click(message)
            .build(arena, theme)
    };
    let mut cards = Vec::new();
    for (agent, program) in Agent::ALL.into_iter().zip(found) {
        let name = text_medium(arena, agent.name(), c.text, theme.type_scale.body);
        let about = match (agent, program) {
            (Agent::Eay, _) => "Any model, through a running eay-core.",
            (_, Some(_)) => "Uses your own login, settings, skills and MCP servers.",
            (_, None) => "Not installed on this computer.",
        };
        let about = text(arena, about, c.text_muted, theme.type_scale.small);
        let mut buttons = Vec::new();
        if program.is_some() {
            let variant = if agent == app.default_agent {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            };
            let start = Msg::Run(Command::StartAgent(agent));
            buttons.push(button(arena, "Start", variant, start));
            if agent.can_resume() {
                let resume = Msg::Run(Command::ResumeAgent(agent));
                buttons.push(button(arena, "Resume", ButtonVariant::Secondary, resume));
            }
        } else {
            let install = Msg::InstallAgent(agent);
            let label = "How to install";
            buttons.push(button(arena, label, ButtonVariant::Secondary, install));
            let again = Msg::ChooseAgent;
            buttons.push(button(arena, "Check again", ButtonVariant::Ghost, again));
        }
        let buttons = div().row().wrap().gap(8.0).pt(6.0).children(buttons);
        let buttons = buttons.build(arena);
        cards.push(
            div()
                .col()
                .w_full()
                .shrink_0()
                .gap(4.0)
                .px(16.0)
                .py(14.0)
                .border_bottom(1.0, c.border)
                .children([name, about, buttons])
                .build(arena),
        );
    }
    div()
        .col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_y(AGENTS_SCROLL)
        .children(cards)
        .build(arena)
}

fn editor(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme, sizes: Sizes) -> NodeId {
    let c = &theme.colors;
    let content = match app.active_tab() {
        None => {
            let keys = shortcut(Command::QuickOpen).unwrap_or_default();
            hint(
                arena,
                theme,
                &format!("Open a file from the list, or press {keys}."),
            )
        }
        Some(tab) => match &tab.content {
            Content::Loading => hint(arena, theme, "Loading…"),
            Content::Problem(problem) => hint(arena, theme, problem),
            Content::Lines(lines) if lines.is_empty() => hint(arena, theme, "This file is empty."),
            Content::Lines(lines) => {
                let digits = lines.len().to_string().len();
                rows(
                    arena,
                    editor_scroll(&tab.path),
                    lines.len(),
                    LINE,
                    sizes.editor_height,
                    |arena, index| {
                        let number = format!("{:>digits$}", index + 1);
                        let number = text_mono(arena, number, c.text_muted.with_alpha(0.6), 12.5);
                        let number = text_no_wrap(arena, number);
                        let line = text_mono(arena, lines[index].as_str(), c.text, 12.5);
                        let line = line_text(arena, line);
                        div()
                            .row()
                            .w_full()
                            .h(LINE)
                            .shrink_0()
                            .items_center()
                            .gap(16.0)
                            .pl(12.0)
                            .children([number, line])
                            .build(arena)
                    },
                )
            }
        },
    };
    div()
        .col()
        .w_full()
        .h(sizes.editor_height)
        .shrink_0()
        .clip()
        .on_click(Msg::FocusEditor)
        .tab_stop(false)
        .child(content)
        .build(arena)
}

fn status_bar(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let c = &theme.colors;
    let (message, color) = match &app.notice {
        Some(notice) => (notice.clone(), c.danger),
        None => (app.root().display().to_string(), c.text_muted),
    };
    let message = text(arena, message, color, theme.type_scale.caption);
    let message = line_text(arena, message);
    let buttons = [
        (IconKind::PanelLeft, "Files", Panel::Files),
        (IconKind::PanelBottom, "Terminal", Panel::Terminal),
        (IconKind::PanelRight, "Agents", Panel::Agents),
    ]
    .map(|(icon, label, panel)| icon_button(arena, theme, icon, label, Command::Toggle(panel)));
    div()
        .row()
        .w_full()
        .h(STATUS)
        .shrink_0()
        .items_center()
        .gap(2.0)
        .pl(12.0)
        .pr(6.0)
        .bg(c.surface)
        .border_top(1.0, c.border)
        .children(std::iter::once(message).chain(buttons))
        .build(arena)
}

fn palette_view(palette: &Palette, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let c = &theme.colors;
    let hint_text = match palette.kind {
        PaletteKind::Files => "Name of a file",
        PaletteKind::Recent => "Name of a folder",
        _ => "Name of a command",
    };
    let field = TextInput::new(palette.query.as_str())
        .placeholder(hint_text)
        .field_id(FIELD)
        .build(arena, theme);
    let height = picks_height(palette.items.len(), arena.viewport_height);
    let list = if palette.items.is_empty() {
        let message = hint(arena, theme, "Nothing found.");
        div().col().w_full().h(height).child(message).build(arena)
    } else {
        rows(
            arena,
            PICKS_SCROLL,
            palette.items.len(),
            PICK,
            height,
            |arena, index| {
                let item = &palette.items[index];
                let selected = index == palette.selected;
                let label = text(arena, item.label.as_str(), c.text, theme.type_scale.small);
                let label = text_no_wrap(arena, label);
                let label = div().row().shrink_0().child(label).build(arena);
                let detail = text(
                    arena,
                    item.detail.as_str(),
                    c.text_muted,
                    theme.type_scale.caption,
                );
                let detail = text_no_wrap(arena, detail);
                let detail = div()
                    .row()
                    .grow(1.0)
                    .min_w(0.0)
                    .clip()
                    .justify_end()
                    .child(detail)
                    .build(arena);
                let mut line = div()
                    .row()
                    .w_full()
                    .h(PICK)
                    .shrink_0()
                    .items_center()
                    .gap(12.0)
                    .pl(10.0)
                    // Room for the scroll bar.
                    .pr(16.0)
                    .rounded(theme.radius.sm)
                    .cursor(CursorStyle::Pointer)
                    .accessible(
                        Accessible::new(AccessRole::MenuItem, item.label.as_str())
                            .selected(selected),
                    )
                    .tab_stop(false)
                    .on_click(Msg::Pick(index))
                    .children([label, detail]);
                line = if selected {
                    line.bg(c.accent.with_alpha(0.18))
                } else {
                    line.hover_bg(c.hover)
                };
                line.build(arena)
            },
        )
    };
    let title = text_medium(
        arena,
        palette.title(),
        c.text_muted,
        theme.type_scale.caption,
    );
    card(
        arena,
        theme,
        Some(56.0),
        620.0,
        palette.title(),
        vec![title, field, list],
    )
}

/// A box over the dimmed window. It is centred, or starts at `top`. A click next to it and
/// Escape close it, and Tab stays inside.
///
/// This is not eayui's `Modal`, because that one gives its body no height in 0.26.0.
fn card(
    arena: &mut UiArena,
    theme: &EayTheme,
    top: Option<f32>,
    width: f32,
    label: &str,
    children: Vec<NodeId>,
) -> NodeId {
    let c = &theme.colors;
    let panel = div()
        .col()
        .w(arena.fit_width(width, 16.0))
        .gap(theme.space.md)
        .p(theme.space.lg)
        .bg(c.elevated)
        .border(1.0, c.border_strong)
        .rounded(theme.radius.lg)
        .box_shadow(theme.shadow.lg)
        .accessible(Accessible::new(AccessRole::Dialog, label).modal(true))
        .blocks_pointer()
        .children(children)
        .build(arena);
    arena.set_focus_trap(panel);
    arena.set_modal_dismiss(Msg::Dismiss);
    let scrim = div()
        .absolute()
        .inset_all(0.0)
        .bg(c.canvas.with_alpha(0.6))
        .blocks_pointer()
        .tab_stop(false)
        .on_click(Msg::Dismiss)
        .build(arena);
    let mut place = div()
        .col()
        .absolute()
        .inset_all(0.0)
        .items_center()
        .z_index(1);
    place = match top {
        Some(top) => place.pt(top),
        None => place.justify_center(),
    };
    let place = place.child(panel).build(arena);
    div()
        .absolute()
        .inset_all(0.0)
        .z_index(100)
        .children([scrim, place])
        .build(arena)
}

fn dialog_view(dialog: &Dialog, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let button = |arena: &mut UiArena, label: &str, variant, msg| {
        Button::new(label)
            .variant(variant)
            .size(ButtonSize::Sm)
            .on_click(msg)
            .build(arena, theme)
    };
    let name_field = |arena: &mut UiArena, name: &str, problem: &Option<String>| {
        let mut field = TextInput::new(name).label("Name").field_id(FIELD);
        if let Some(problem) = problem {
            field = field.invalid(true).hint(problem.as_str());
        }
        field.build(arena, theme)
    };
    let (title, description, body, confirm, variant) = match dialog {
        Dialog::New {
            folder,
            is_folder,
            name,
            problem,
        } => (
            if *is_folder { "New folder" } else { "New file" }.to_string(),
            format!("In {}", folder.display()),
            Some(name_field(arena, name, problem)),
            "Create",
            ButtonVariant::Primary,
        ),
        Dialog::Rename {
            path,
            name,
            problem,
        } => (
            format!("Rename {}", name_of(path)),
            String::new(),
            Some(name_field(arena, name, problem)),
            "Rename",
            ButtonVariant::Primary,
        ),
        Dialog::Delete { path, is_folder } => (
            format!("Move {} to the trash?", name_of(path)),
            if *is_folder {
                "Everything in this folder goes with it. You can restore it from the trash."
            } else {
                "You can restore it from the trash."
            }
            .to_string(),
            None,
            "Move to trash",
            ButtonVariant::Danger,
        ),
    };
    let cancel = button(arena, "Cancel", ButtonVariant::Secondary, Msg::Dismiss);
    let confirm = button(arena, confirm, variant, Msg::Confirm);
    let c = &theme.colors;
    let heading = text_semibold(arena, title.as_str(), c.text, theme.type_scale.heading);
    let mut children = vec![heading];
    if !description.is_empty() {
        children.push(text(
            arena,
            description,
            c.text_muted,
            theme.type_scale.small,
        ));
    }
    children.extend(body);
    children.push(
        div()
            .row()
            .w_full()
            .justify_end()
            .gap(theme.space.sm)
            .children([cancel, confirm])
            .build(arena),
    );
    card(arena, theme, None, 440.0, &title, children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_keeps_room_in_a_small_window() {
        let sizes = Sizes::fit((640.0, 400.0), Some(500.0), Some(500.0), Some(900.0));
        assert!(640.0 - sizes.files - sizes.agents - 2.0 * LINE_GRIP >= MIN_EDITOR.0 - 0.01);
        assert!(sizes.files >= MIN_PANEL && sizes.agents >= MIN_PANEL);
        assert!(sizes.editor_height >= MIN_EDITOR.1 - 0.01);
    }

    #[test]
    fn panels_get_what_they_ask_for_when_it_fits() {
        let sizes = Sizes::fit((1280.0, 800.0), Some(260.0), None, Some(220.0));
        assert_eq!(
            (sizes.files, sizes.agents, sizes.terminal),
            (260.0, 0.0, 220.0)
        );
        assert_eq!(
            sizes.editor_height,
            800.0 - STATUS - HEADER - LINE_GRIP - 220.0
        );
    }
}
