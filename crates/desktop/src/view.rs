//! How the main window looks. Nothing here changes the state or touches the disk.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use eayui_components::{
    compute_virtual_window, Button, ButtonSize, ButtonVariant, ControlSize, Icon, IconKind,
    TextInput,
};
use eayui_core::{
    div, text, text_medium, text_no_wrap, text_semibold, AccessRole, Accessible, CursorStyle,
    EayTheme, NodeId, ScrollId, UiArena,
};

use crate::agents::Agent;
use crate::app::{Content, DesktopApp, Focus, Msg, Tab};
use crate::changes_view;
use crate::commands::{shortcut, Command, Panel};
use crate::editor::{self, Document};
use crate::git::Kind;
use crate::overlay::{Dialog, Overlay, Palette, PaletteKind};
use crate::terminal::{self, Life};
use crate::tree::{Row, RowKind};

/// Height of a row in the file tree.
pub const ROW: f32 = 24.0;
/// Height of a line in the palette.
pub const PICK: f32 = 32.0;
pub const TREE_SCROLL: ScrollId = 1;
pub const PICKS_SCROLL: ScrollId = 2;
const TABS_SCROLL: ScrollId = 3;
const AGENTS_SCROLL: ScrollId = 6;
/// The text field of the palette and the dialogs.
pub const FIELD: u64 = 1;
pub const FIND_FIELD: u64 = 2;
pub const REPLACE_FIELD: u64 = 3;
/// Height of a line of controls above the open file.
pub const BAR: f32 = 42.0;

pub const MIN_PANEL: f32 = 120.0;
pub const MAX_PANEL: f32 = 1600.0;
const MIN_EDITOR: (f32, f32) = (220.0, 120.0);
const HEADER: f32 = 34.0;
const STATUS: f32 = 26.0;
/// The question before changes are discarded names this many files.
const MAX_NAMES: usize = 20;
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

    /// Width and height that the text of the open file has.
    pub fn code_room(self, app: &DesktopApp) -> (f32, f32) {
        let height = self.editor_height - bars(app) as f32 * BAR;
        (self.editor_width, height.max(0.0))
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
pub fn rows(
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

pub fn line_text(arena: &mut UiArena, node: NodeId) -> NodeId {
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

pub fn hint(arena: &mut UiArena, theme: &EayTheme, message: &str) -> NodeId {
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
    let changes = &app.changes;
    let head = if changes.status.is_some() || changes.open {
        let buttons = if changes.open { Vec::new() } else { buttons };
        let count = match changes.count() {
            0 => "Changes".to_string(),
            count => format!("Changes {count}"),
        };
        let sides = [
            (name_of(app.root()), !changes.open, Command::FocusFiles),
            (count, changes.open, Command::ShowChanges),
        ]
        .map(|(label, active, command)| side_tab(arena, theme, label, active, command));
        let room = div().row().grow(1.0).min_w(0.0).build(arena);
        let children = sides.into_iter().chain([room]).chain(buttons).collect();
        tab_bar(arena, theme, children)
    } else {
        header(arena, theme, &name_of(app.root()), buttons)
    };
    if changes.open {
        let mut children = vec![head];
        children.extend(changes_view::panel(app, arena, theme));
        return div()
            .col()
            .w(width)
            .h_full()
            .shrink_0()
            .clip()
            .bg(theme.colors.surface)
            .children(children)
            .build(arena);
    }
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

fn side_tab(
    arena: &mut UiArena,
    theme: &EayTheme,
    label: String,
    active: bool,
    command: Command,
) -> NodeId {
    let c = &theme.colors;
    let color = if active { c.text } else { c.text_muted };
    let line = if active {
        c.accent
    } else {
        c.accent.with_alpha(0.0)
    };
    let short = text(arena, label.as_str(), color, theme.type_scale.small);
    let short = line_text(arena, short);
    let tab = div()
        .row()
        .h_full()
        .min_w(0.0)
        .items_center()
        .px(10.0)
        .hover_bg(c.hover)
        .border_bottom(2.0, line)
        .cursor(CursorStyle::Pointer)
        .accessible(Accessible::new(AccessRole::Tab, label).selected(active))
        .on_click(Msg::Run(command))
        .child(short);
    tab.build(arena)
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
    /// Has unsaved edits.
    changed: bool,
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
        let mut children = vec![label, close];
        let mut spoken = tab.name;
        if tab.changed {
            let dot = div().w(7.0).h(7.0).shrink_0().rounded(3.5).bg(c.accent);
            children.insert(0, dot.build(arena));
            spoken.push_str(", unsaved");
        }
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
                .accessible(Accessible::new(AccessRole::Tab, spoken).selected(tab.active))
                .on_click(tab.open)
                .children(children)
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
        changed: tab.is_changed(),
        active: index == app.active && !app.changes.diff_shown,
        open: Msg::Tab(index),
        close: Msg::CloseTab(index),
    });
    let diff = app.changes.diff.as_ref().map(|diff| TabLabel {
        name: format!("{} (changes)", name_of(Path::new(&diff.entry.path))),
        changed: false,
        active: app.changes.diff_shown,
        open: Msg::DiffTab,
        close: Msg::CloseDiff,
    });
    let labels = labels.chain(diff);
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
            changed: false,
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

/// Lines of controls above the open file.
fn bars(app: &DesktopApp) -> usize {
    let Some(document) = app.active_tab().and_then(Tab::document) else {
        return 0;
    };
    usize::from(document.conflict.is_some())
        + usize::from(app.find.open)
        + usize::from(app.find.open && app.find.replacing)
}

pub fn bar(arena: &mut UiArena, theme: &EayTheme, children: Vec<NodeId>) -> NodeId {
    div()
        .row()
        .w_full()
        .h(BAR)
        .shrink_0()
        .clip()
        .items_center()
        .gap(6.0)
        .px(12.0)
        .bg(theme.colors.surface)
        .border_bottom(1.0, theme.colors.border)
        .children(children)
        .build(arena)
}

pub fn small_button(
    arena: &mut UiArena,
    theme: &EayTheme,
    label: &str,
    variant: ButtonVariant,
    message: Msg,
) -> NodeId {
    let button = Button::new(label)
        .variant(variant)
        .size(ButtonSize::Xs)
        .on_click(message)
        .build(arena, theme);
    div().row().shrink_0().child(button).build(arena)
}

fn conflict_bar(arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let message = "This file changed on disk, and you have unsaved edits.";
    let message = text(arena, message, theme.colors.warning, theme.type_scale.small);
    let message = line_text(arena, message);
    let disk = small_button(
        arena,
        theme,
        "Use the version on disk",
        ButtonVariant::Secondary,
        Msg::UseDisk,
    );
    let mine = small_button(
        arena,
        theme,
        "Keep my edits",
        ButtonVariant::Secondary,
        Msg::KeepMine,
    );
    bar(arena, theme, vec![message, disk, mine])
}

fn bar_field(
    arena: &mut UiArena,
    theme: &EayTheme,
    value: &str,
    placeholder: &str,
    field: u64,
) -> NodeId {
    let input = TextInput::new(value)
        .placeholder(placeholder)
        .size(ControlSize::Sm)
        .field_id(field)
        .build(arena, theme);
    div().row().w(240.0).min_w(80.0).child(input).build(arena)
}

fn find_bar(
    app: &DesktopApp,
    document: &Document,
    arena: &mut UiArena,
    theme: &EayTheme,
) -> NodeId {
    let c = &theme.colors;
    let find = &app.find;
    let field = bar_field(arena, theme, &find.wanted, "Find", FIND_FIELD);
    let count = match (find.current(document), find.found.len()) {
        _ if find.wanted.is_empty() => String::new(),
        (_, 0) => "No matches".to_string(),
        (Some(index), count) => format!("{} of {count}", index + 1),
        (None, 1) => "1 match".to_string(),
        (None, count) => format!("{count} matches"),
    };
    let count = text(arena, count, c.text_muted, theme.type_scale.small);
    let count = line_text(arena, count);
    let ghost = ButtonVariant::Ghost;
    let case = if find.exact_case {
        ButtonVariant::Secondary
    } else {
        ghost
    };
    let run = Msg::Run;
    let buttons = [
        ("Match case", case, run(Command::MatchCase)),
        ("Previous", ghost, run(Command::FindPrevious)),
        ("Next", ghost, run(Command::FindNext)),
        ("Close", ghost, Msg::CloseFind),
    ]
    .map(|(label, variant, message)| small_button(arena, theme, label, variant, message));
    let children = [field, count].into_iter().chain(buttons).collect();
    bar(arena, theme, children)
}

fn replace_bar(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let field = bar_field(arena, theme, &app.find.new, "Replace with", REPLACE_FIELD);
    let buttons = [
        ("Replace", Command::ReplaceOne),
        ("Replace all", Command::ReplaceAll),
    ]
    .map(|(label, command)| {
        small_button(
            arena,
            theme,
            label,
            ButtonVariant::Secondary,
            Msg::Run(command),
        )
    });
    let children = std::iter::once(field).chain(buttons).collect();
    bar(arena, theme, children)
}

fn editor(app: &DesktopApp, arena: &mut UiArena, theme: &EayTheme, sizes: Sizes) -> NodeId {
    let diff = app.changes.diff.as_ref();
    let content = match app.active_tab() {
        None if app.changes.diff_shown && diff.is_some() => {
            let height = sizes.editor_height;
            let view = |diff| changes_view::diff(diff, arena, theme, sizes.editor_width, height);
            diff.map(view).unwrap_or_default()
        }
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
            Content::Open(document) => {
                let mut parts = Vec::new();
                if document.conflict.is_some() {
                    parts.push(conflict_bar(arena, theme));
                }
                if app.find.open {
                    parts.push(find_bar(app, document, arena, theme));
                }
                if app.find.open && app.find.replacing {
                    parts.push(replace_bar(app, arena, theme));
                }
                let focused = app.focus == Focus::Editor && matches!(app.overlay, Overlay::None);
                parts.push(editor::view::editor(
                    document,
                    &app.find,
                    arena,
                    theme,
                    editor_scroll(&tab.path),
                    sizes.code_room(app),
                    focused,
                ));
                div().col().w_full().children(parts).build(arena)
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
    let about = app.active_tab().and_then(Tab::document).map(|document| {
        let head = document.text.selection.head;
        let mut about = format!("Ln {}, Col {}", head.line + 1, document.cursor_column() + 1);
        match &document.read_only {
            Some(reason) => about.push_str(&format!("   {reason}")),
            None => {
                about.push_str(&format!("   {}", document.format.encoding.name()));
                about.push_str(if document.format.crlf {
                    "   CRLF"
                } else {
                    "   LF"
                });
            }
        }
        about
    });
    let about = text(
        arena,
        about.unwrap_or_default(),
        c.text_muted,
        theme.type_scale.caption,
    );
    let about = text_no_wrap(arena, about);
    let about = div().row().shrink_0().px(10.0).child(about).build(arena);
    let branch = app.changes.status.as_ref().map(|status| {
        let button = Button::new(status.branch.as_str())
            .a11y_label(format!("Branch {}. Switch branch", status.branch))
            .leading_icon(IconKind::GitBranch)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Xs)
            .on_click(Msg::Run(Command::SwitchBranch))
            .build(arena, theme);
        div().row().shrink_0().child(button).build(arena)
    });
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
        .children([message, about].into_iter().chain(branch).chain(buttons))
        .build(arena)
}

fn palette_view(palette: &Palette, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
    let c = &theme.colors;
    let hint_text = match palette.kind {
        PaletteKind::Files => "Name of a file",
        PaletteKind::Recent => "Name of a folder",
        PaletteKind::Branches => "Name of a branch",
        PaletteKind::Search => "Text in any file. A capital letter matches the exact case",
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
        Dialog::Unsaved { path } => (
            format!("Save the changes to {}?", name_of(path)),
            "Without saving, your edits are lost.".to_string(),
            None,
            "Save",
            ButtonVariant::Primary,
        ),
        Dialog::Discard(entries) => {
            let names = |new: bool| {
                let same = entries.iter().filter(|e| (e.kind == Kind::New) == new);
                let names: Vec<&str> = same.map(|entry| entry.path.as_str()).collect();
                // The rest would not fit in the window.
                let more = names.len().saturating_sub(MAX_NAMES);
                let mut list = names[..names.len() - more].join(", ");
                if more > 0 {
                    list.push_str(&format!(" and {more} more"));
                }
                list
            };
            let mut about = Vec::new();
            for (list, what) in [
                (names(false), "These changes are lost for good"),
                (names(true), "These new files go to the trash"),
            ] {
                if !list.is_empty() {
                    about.push(format!("{what}: {list}."));
                }
            }
            let title = match &entries[..] {
                [one] => format!("Discard the changes to {}?", name_of(Path::new(&one.path))),
                many => format!("Discard the changes to {} files?", many.len()),
            };
            (
                title,
                about.join(" "),
                None,
                "Discard",
                ButtonVariant::Danger,
            )
        }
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
    let mut buttons = vec![cancel, confirm];
    if matches!(dialog, Dialog::Unsaved { .. }) {
        let drop = button(
            arena,
            "Don't save",
            ButtonVariant::Secondary,
            Msg::DropEdits,
        );
        buttons.insert(1, drop);
    }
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
            .children(buttons)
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
