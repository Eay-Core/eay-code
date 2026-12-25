//! The state of the main window and how it changes.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eayui_components::virtual_reveal;
use eayui_core::app::{AppHandle, FileDialogRequest, FileDialogResult};
use eayui_core::{
    Action, EayApp, EayTheme, Message, ModifiersState, NamedKey, NodeId, ScrollId, UiArena,
    WindowConfig,
};

use crate::agents::{self, Agent, Found};
use crate::changes::{can_discard, Changes};
use crate::changes_view;
use crate::commands::{self, Command, Panel};
use crate::drafts::Drafts;
use crate::editor::file::SaveError;
use crate::editor::text::{Pos, Text};
use crate::editor::{self, Document, Find};
use crate::files::{self, IndexedFile};
use crate::git::{self, Action as GitAction, FileChange, GitWatch};
use crate::jobs::{Done, Job, Jobs, Unparsed};
use crate::overlay::{Dialog, Overlay, Palette, PaletteKind, Pick};
use crate::store::{Change, FolderState, PanelState, Saved, Saver, ThemeChoice};
use crate::terminal::{self, Launch, Life, Session};
use crate::theme;
use crate::tree::{FileTree, Outcome};
use crate::view;
use crate::watch::Watch;
use eayui_core::app::ClipboardData;

const MIN_WINDOW: (f32, f32) = (640.0, 400.0);
const RESIZE_STEP: f32 = 40.0;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Msg {
    /// A background job has a result.
    Wake,
    Run(Command),
    /// Click on a row of the tree.
    Row(PathBuf),
    RowMenu(PathBuf),
    Tab(usize),
    CloseTab(usize),
    FocusEditor,
    /// The pointer is held down on the open file.
    EditorPointer,
    EditorTab,
    EditorBackTab,
    /// Closes a tab without saving.
    DropEdits,
    /// The two answers when a file with unsaved edits changed on disk.
    UseDisk,
    KeepMine,
    CloseFind,
    /// Dragging the line next to a panel.
    Resize(Panel),
    /// Click on a line of the palette.
    Pick(usize),
    /// Closes the palette or dialog.
    Dismiss,
    /// The main button of a dialog.
    Confirm,
    FolderPicked(PathBuf),
    Failed(String),
    /// A terminal has new output or ended.
    Terminals,
    FocusTerminal(Panel),
    /// The pointer is held down on a terminal.
    Pointer(Panel),
    TabKey(Panel),
    BackTabKey(Panel),
    /// Click on a tab of a terminal or agent.
    PanelTab(Panel, usize),
    ClosePanelTab(Panel, usize),
    /// Shows the list of agents to start.
    ChooseAgent,
    InstallAgent(Agent),
    /// Click on a changed file.
    Change(FileChange),
    /// Stages the file, or unstages it.
    Stage(FileChange),
    Discard(FileChange),
    OpenChanged(FileChange),
    DiffTab,
    CloseDiff,
    Ignore,
}

impl Message for Msg {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Files,
    /// The list of changed files.
    Changes,
    /// The message for a commit.
    Message,
    /// The open file or diff.
    Editor,
    /// The search in the open file.
    Find,
    /// The terminal or the agent.
    Terminal(Panel),
}

pub enum Content {
    Loading,
    Open(Box<Document>),
    /// Why there is nothing to show.
    Problem(String),
}

pub struct Tab {
    pub path: PathBuf,
    pub content: Content,
}

impl Tab {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            content: Content::Loading,
        }
    }

    pub fn name(&self) -> String {
        view::name_of(&self.path)
    }

    pub fn document(&self) -> Option<&Document> {
        match &self.content {
            Content::Open(document) => Some(document),
            _ => None,
        }
    }

    fn document_mut(&mut self) -> Option<&mut Document> {
        match &mut self.content {
            Content::Open(document) => Some(document),
            _ => None,
        }
    }

    pub fn is_changed(&self) -> bool {
        self.document().is_some_and(Document::is_changed)
    }
}

/// The terminals or agents of one panel.
#[derive(Default)]
pub struct Group {
    pub sessions: Vec<Session>,
    pub active: usize,
}

impl Group {
    pub fn current(&self) -> Option<&Session> {
        self.sessions.get(self.active)
    }

    fn current_mut(&mut self) -> Option<&mut Session> {
        self.sessions.get_mut(self.active)
    }

    fn close(&mut self, index: usize) {
        if index < self.sessions.len() {
            self.sessions.remove(index);
            if index < self.active || self.active >= self.sessions.len() {
                self.active = self.active.saturating_sub(1);
            }
        }
    }
}

type OpenWindow = Box<dyn Fn(&Path) -> std::io::Result<()>>;

pub struct DesktopApp {
    title: String,
    pub(crate) theme: EayTheme,
    theme_choice: ThemeChoice,
    theme_picked: bool,
    system_dark: bool,
    pub(crate) tree: FileTree,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    pub(crate) focus: Focus,
    files: PanelState,
    agents: PanelState,
    terminal: PanelState,
    pub(crate) shells: Group,
    pub(crate) agent_runs: Group,
    last_session: u64,
    pub(crate) found_agents: Option<Found>,
    pub(crate) default_agent: Agent,
    agent_picked: bool,
    /// The agents panel lists the agents although some are running.
    pub(crate) choosing_agent: bool,
    /// Size of the dragged panel when the drag started.
    drag_from: Option<f32>,
    window: (f32, f32),
    pub(crate) overlay: Overlay,
    index: Vec<IndexedFile>,
    pub(crate) notice: Option<String>,
    jobs: Jobs,
    handle: Option<AppHandle>,
    watch: Option<Watch>,
    store_file: Option<PathBuf>,
    saver: Option<Saver>,
    last_change: Option<Change>,
    open_window: OpenWindow,
    // Requests that need the arena, done before the next frame.
    focus_field: bool,
    reveal_row: bool,
    reveal_pick: bool,
    pub(crate) find: Find,
    focus_find: bool,
    drafts: Option<Drafts>,
    close_when_saved: Option<PathBuf>,
    /// A place to show once its file is loaded.
    go_to: Option<(PathBuf, usize, (usize, usize))>,
    /// Takes back the scrolling of a page key.
    undo_scroll: bool,
    /// How far the open file is scrolled sideways and down.
    editor_shift: (f32, f32),
    pub(crate) changes: Changes,
    /// Scrolls the diff by this much.
    scroll_diff: f32,
    terminal_had_keys: bool,
    /// Where the open file was scrolled to in the last frame.
    editor_offset: (ScrollId, f32),
    /// A new file that is selected once its folder is listed again.
    show_when_listed: Option<PathBuf>,
}

impl DesktopApp {
    /// `store_file` holds what is remembered between runs; `None` remembers nothing.
    pub fn new(folder: &Path, store_file: Option<PathBuf>, open_window: OpenWindow) -> Self {
        let saved = store_file.as_deref().map(Saved::load).unwrap_or_default();
        let state = saved.folder(folder);
        let tabs: Vec<Tab> = state.tabs.into_iter().map(Tab::new).collect();
        let title = match folder.file_name() {
            Some(name) => format!("{} - eay-code", name.to_string_lossy()),
            None => "eay-code".to_string(),
        };
        let side = |size: f32| if size.is_finite() { size } else { 0.0 };
        let drafts = store_file
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| Drafts::new(dir.join("drafts")));
        let mut app = Self {
            title,
            theme: theme::brand(true),
            theme_choice: saved.theme,
            theme_picked: false,
            system_dark: true,
            tree: FileTree::new(folder.to_path_buf(), state.open_folders),
            active: state.active_tab.min(tabs.len().saturating_sub(1)),
            tabs,
            focus: Focus::Files,
            files: state.files,
            agents: state.agents,
            terminal: state.terminal,
            shells: Group::default(),
            agent_runs: Group::default(),
            last_session: 0,
            found_agents: None,
            default_agent: saved.agent,
            agent_picked: false,
            choosing_agent: false,
            drag_from: None,
            window: (
                side(state.window.0).clamp(MIN_WINDOW.0, 8000.0),
                side(state.window.1).clamp(MIN_WINDOW.1, 8000.0),
            ),
            overlay: Overlay::None,
            index: Vec::new(),
            notice: None,
            jobs: Jobs::new(),
            handle: None,
            watch: None,
            saver: store_file.clone().map(Saver::new),
            store_file,
            last_change: None,
            open_window,
            focus_field: false,
            reveal_row: false,
            reveal_pick: false,
            find: Find::default(),
            focus_find: false,
            drafts,
            close_when_saved: None,
            go_to: None,
            undo_scroll: false,
            editor_shift: (0.0, 0.0),
            changes: Changes::default(),
            scroll_diff: 0.0,
            terminal_had_keys: false,
            editor_offset: (0, 0.0),
            show_when_listed: None,
        };
        app.apply_theme();
        app
    }

    pub(crate) fn root(&self) -> &Path {
        self.tree.root()
    }

    pub(crate) fn panel(&self, panel: Panel) -> PanelState {
        match panel {
            Panel::Files => self.files,
            Panel::Agents => self.agents,
            Panel::Terminal => self.terminal,
        }
    }

    fn panel_mut(&mut self, panel: Panel) -> &mut PanelState {
        match panel {
            Panel::Files => &mut self.files,
            Panel::Agents => &mut self.agents,
            Panel::Terminal => &mut self.terminal,
        }
    }

    /// The open file, unless a diff is in front of it.
    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.tabs
            .get(self.active)
            .filter(|_| !self.changes.diff_shown)
    }

    fn apply_theme(&mut self) {
        self.theme = theme::brand(self.is_dark());
    }

    fn list(&mut self, folder: PathBuf) {
        let ignored = self.tree.is_ignored(&folder);
        self.jobs.run(Job::List { folder, ignored });
    }

    fn list_all(&mut self) {
        let folders: Vec<_> = self.tree.listed().cloned().collect();
        for folder in folders {
            self.list(folder);
        }
    }

    fn follow(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Nothing => {}
            Outcome::List(folder) => self.list(folder),
            Outcome::OpenFile(path) => self.open_file(&path),
        }
    }

    fn open_file(&mut self, path: &Path) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.path == path) {
            self.show_tab(index);
            return;
        }
        self.changes.diff_shown = false;
        // Next to the current tab, where the user is looking.
        self.active = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(self.active, Tab::new(path.to_path_buf()));
        self.read(self.active);
    }

    fn read(&mut self, index: usize) {
        let tab = &self.tabs[index];
        // Edits from the last time belong to a file that opens, not to one that is open.
        let drafts = match tab.content {
            Content::Open(_) => None,
            _ => self.drafts.as_ref().map(|drafts| drafts.dir.clone()),
        };
        self.jobs.run(Job::Read(tab.path.clone(), drafts));
    }

    /// Closes a tab, after a question if it has unsaved edits.
    fn ask_to_close(&mut self, index: usize) {
        match self.tabs.get(index) {
            Some(tab) if tab.is_changed() => {
                let path = tab.path.clone();
                self.show_tab(index);
                self.show_dialog(Dialog::Unsaved { path });
            }
            _ => self.close_tab(index),
        }
    }

    fn save(&mut self, index: usize) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let path = tab.path.clone();
        if let Some((bytes, known)) = tab.document_mut().and_then(Document::start_saving) {
            self.jobs.run(Job::Save { path, bytes, known });
        }
    }

    fn saved(&mut self, path: &Path, result: Result<u64, SaveError>) {
        let closing = self.close_when_saved.take_if(|closing| closing == path);
        let Some(index) = self.tabs.iter().position(|tab| tab.path == path) else {
            return;
        };
        if let Some(document) = self.tabs[index].document_mut() {
            document.saved(&result);
        }
        match result {
            Ok(_) if closing.is_some() && !self.tabs[index].is_changed() => {
                return self.close_tab(index);
            }
            Err(SaveError::Failed(error)) => {
                let name = view::name_of(path);
                self.notice = Some(format!("Could not save {name}: {error}"));
            }
            // Reading the file shows the question about the two versions.
            Ok(_) | Err(SaveError::Changed) => {}
        }
        self.read(index);
    }

    /// The open file, while it has the keyboard.
    fn editing(&mut self) -> Option<&mut Document> {
        match (self.focus, &self.overlay) {
            (Focus::Editor, Overlay::None) => self.document(),
            _ => None,
        }
    }

    fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs
            .get_mut(self.active)
            .filter(|_| !self.changes.diff_shown)
    }

    fn document(&mut self) -> Option<&mut Document> {
        self.active_tab_mut()?.document_mut()
    }

    fn show_tab(&mut self, index: usize) {
        self.active = index;
        self.changes.diff_shown = false;
    }

    /// Lets git do something after what it does already.
    fn act(&mut self, action: GitAction) {
        let files = match &action {
            GitAction::Stage(files) | GitAction::Unstage(files) | GitAction::Discard(files) => {
                Some(files)
            }
            _ => None,
        };
        if files.is_some_and(Vec::is_empty) {
            return;
        }
        self.changes.waiting.push_back(action);
        if self.changes.waiting.len() == 1 {
            self.next_action();
        }
    }

    fn next_action(&mut self) {
        if let (Some(action), Some(status)) = (self.changes.waiting.front(), &self.changes.status) {
            self.jobs.run(Job::Git(status.top.clone(), action.clone()));
        } else {
            self.changes.waiting.clear();
        }
    }

    fn acted(&mut self, action: &GitAction, result: Result<(), String>) {
        self.changes.waiting.pop_front();
        match (action, result) {
            (_, Err(error)) => {
                // The rest was asked for with a success of this one in mind.
                self.changes.waiting.clear();
                self.notice = Some(error);
            }
            (GitAction::Commit(message), Ok(())) if self.changes.message.trim() == message => {
                self.changes.message.clear();
            }
            _ => {}
        }
        self.next_action();
        if let Some(watch) = &self.changes.watch {
            watch.look();
        }
    }

    fn show_change(&mut self, entry: FileChange) {
        self.changes.show_diff(entry);
        self.read_diff();
    }

    fn read_diff(&mut self) {
        if let (Some(diff), Some(status)) = (&self.changes.diff, &self.changes.status) {
            let job = Job::Diff(status.top.clone(), diff.entry.clone());
            self.jobs.run(job);
        }
    }

    fn open_changed(&mut self, entry: &FileChange) {
        if let Some(path) = self.changed_path(entry) {
            self.open_file(&path);
            self.focus = Focus::Editor;
        }
    }

    fn changed_path(&self, entry: &FileChange) -> Option<PathBuf> {
        let top = &self.changes.status.as_ref()?.top;
        // The way git writes the folder can differ from the way the tree does.
        let top = self
            .root()
            .ancestors()
            .find(|folder| *folder == top)
            .unwrap_or(top);
        let join = |path: PathBuf, part| path.join(part);
        Some(entry.path.split('/').fold(top.to_path_buf(), join))
    }

    fn ask_to_discard(&mut self, mut entries: Vec<FileChange>) {
        entries.retain(can_discard);
        if !entries.is_empty() {
            self.show_dialog(Dialog::Discard(entries));
        }
    }

    fn change_key(&mut self, key: NamedKey) {
        let step = match key {
            NamedKey::ArrowDown => 1,
            NamedKey::ArrowUp => -1,
            NamedKey::Home => isize::MIN / 2,
            NamedKey::End => isize::MAX / 2,
            NamedKey::PageUp | NamedKey::PageDown => return self.diff_key(key),
            _ => {
                let Some(entry) = self.changes.selected.clone() else {
                    return;
                };
                match key {
                    NamedKey::Enter => self.open_changed(&entry),
                    NamedKey::Space => self.update(Msg::Stage(entry)),
                    NamedKey::Delete => self.ask_to_discard(vec![entry]),
                    _ => {}
                }
                return;
            }
        };
        self.changes.move_by(step);
        if let Some(entry) = self.changes.selected.clone() {
            self.show_change(entry);
        }
        self.reveal_row = true;
    }

    fn diff_key(&mut self, key: NamedKey) {
        let height = view::Sizes::of(self, self.window).editor_height;
        let page = changes_view::diff_height(height) - editor::view::LINE;
        self.scroll_diff = match key {
            NamedKey::ArrowDown => editor::view::LINE,
            NamedKey::ArrowUp => -editor::view::LINE,
            NamedKey::PageDown => page,
            NamedKey::PageUp => -page,
            NamedKey::Home => f32::MIN,
            NamedKey::End => f32::MAX,
            _ => return,
        };
    }

    fn prepare_diff(&mut self, arena: &mut UiArena) {
        let scroll = changes_view::DIFF_SCROLL;
        let by = std::mem::take(&mut self.scroll_diff);
        let height = view::Sizes::of(self, self.window).editor_height;
        let Some(diff) = &self.changes.diff else {
            return;
        };
        if let Some(Ok(lines)) = &diff.lines {
            let all = lines.len() as f32 * editor::view::LINE;
            let last = (all - changes_view::diff_height(height)).max(0.0);
            if by != 0.0 {
                // eayui has already scrolled for a page key when the pointer is over the diff.
                let from = self.editor_offset.1.min(last);
                arena.set_scroll_offset(scroll, (from + by).clamp(0.0, last));
            }
        } else {
            arena.set_scroll_offset(scroll, 0.0);
        }
        self.editor_offset = (scroll, arena.scroll_offset(scroll));
    }

    /// Runs a step of the search with an up to date list of matches.
    fn with_find(&mut self, step: impl FnOnce(&mut Find, &Path, &mut Document)) {
        if self.changes.diff_shown {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let path = tab.path.clone();
        if let Some(document) = tab.document_mut() {
            self.find.refresh(&path, document);
            step(&mut self.find, &path, document);
        }
    }

    fn show_find(&mut self, replacing: bool) {
        let Some(document) = self.document() else {
            return;
        };
        let selection = document.text.selection;
        let one_line = selection.start().line == selection.end().line;
        let selected = document.text.selected();
        if one_line && !selected.is_empty() {
            self.find.wanted = selected;
        }
        self.find.open = true;
        self.find.replacing = replacing;
        self.focus = Focus::Find;
        self.focus_find = true;
    }

    fn close_find(&mut self) {
        self.find.open = false;
        self.focus = Focus::Editor;
    }

    fn close_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let tab = self.tabs.remove(index);
            if let (true, Some(drafts)) = (tab.is_changed(), &self.drafts) {
                drafts.set(&tab.path, None);
            }
            if index < self.active || self.active == self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
        }
    }

    /// Selects `path` in the tree and opens the folders above it.
    fn reveal(&mut self, path: &Path) {
        for folder in self.tree.reveal(path) {
            self.list(folder);
        }
        self.reveal_row = true;
    }

    fn take_results(&mut self) {
        while let Some(done) = self.jobs.next_result() {
            match done {
                Done::Listed(folder, result) => {
                    // It may have been renamed or closed for good in the meantime.
                    if self.tree.is_listed(&folder) {
                        self.tree.set_listing(&folder, result);
                    }
                    if let Some(path) = self
                        .show_when_listed
                        .take_if(|path| path.parent() == Some(&folder))
                    {
                        self.tree.select(&path);
                        self.reveal_row = true;
                    }
                }
                Done::Read(path, result) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path == path) {
                        let name = view::name_of(&path);
                        match (&mut tab.content, result) {
                            (Content::Open(open), Ok(fresh)) => open.refresh(*fresh),
                            (_, Ok(fresh)) => tab.content = Content::Open(fresh),
                            (content, Err(err)) if err.kind() == ErrorKind::NotFound => {
                                let keep = match content {
                                    Content::Open(open) => open.file_gone(),
                                    _ => false,
                                };
                                if keep {
                                    self.notice = Some(format!("{name} was deleted on disk."));
                                } else {
                                    let problem = "This file is not there any more.";
                                    tab.content = Content::Problem(problem.into());
                                }
                            }
                            (Content::Open(_), Err(err)) => {
                                self.notice = Some(format!("Could not read {name}: {err}"));
                            }
                            (_, Err(err)) => tab.content = Content::Problem(err.to_string()),
                        }
                    }
                }
                Done::Parsed(path, syntax) => {
                    let tab = self.tabs.iter_mut().find(|tab| tab.path == path);
                    if let Some(document) = tab.and_then(Tab::document_mut) {
                        document.parsed(syntax);
                    }
                }
                Done::Saved(path, result) => self.saved(&path, result),
                Done::Found(wanted, found) => {
                    if let Overlay::Palette(palette) = &mut self.overlay {
                        let same = palette.query.trim() == wanted;
                        if palette.kind == PaletteKind::Search && same {
                            palette.show_found(found);
                            self.reveal_pick = true;
                        }
                    }
                }
                Done::Indexed(files) => {
                    self.index = files;
                    self.search();
                }
                Done::Trashed(path, result) => {
                    match result {
                        Ok(()) => self.tabs_gone(&path),
                        Err(error) => {
                            let name = view::name_of(&path);
                            self.notice =
                                Some(format!("Could not move {name} to the trash: {error}"));
                        }
                    }
                    self.list_around(&path);
                }
                Done::Changed(paths) => {
                    self.files_changed(&paths);
                    if let Some(watch) = &self.changes.watch {
                        watch.look();
                    }
                }
                Done::Status(status) => {
                    self.changes.set_status(status);
                    self.read_diff();
                }
                Done::Diffed(entry, lines) => {
                    if let Some(diff) = self.changes.diff.as_mut().filter(|d| d.entry == entry) {
                        let longest = |lines: &Vec<git::Line>| {
                            let columns = lines.iter().map(|line| terminal_width(&line.text));
                            columns.max().unwrap_or(0)
                        };
                        diff.columns = lines.as_ref().map_or(0, longest);
                        diff.lines = Some(lines);
                    }
                }
                Done::Branches(result) => match (result, &mut self.overlay) {
                    (Ok(branches), Overlay::Palette(palette))
                        if palette.kind == PaletteKind::Branches =>
                    {
                        palette.branches = branches;
                        self.search();
                    }
                    (Err(error), _) => self.notice = Some(error),
                    _ => {}
                },
                Done::Acted(action, result) => self.acted(&action, result),
                Done::FoundAgents(found) => self.found_agents = Some(found),
            }
        }
    }

    fn files_changed(&mut self, paths: &HashSet<PathBuf>) {
        let ignore_rules = paths.contains(self.tree.root())
            || paths
                .iter()
                .any(|path| path.file_name().is_some_and(|name| name == ".gitignore"));
        if ignore_rules {
            self.list_all();
        } else {
            let folders: HashSet<_> = paths.iter().filter_map(|path| path.parent()).collect();
            for folder in folders {
                if self.tree.is_listed(folder) {
                    self.list(folder.to_path_buf());
                }
            }
        }
        let all = paths.contains(self.tree.root());
        for index in 0..self.tabs.len() {
            if all || paths.contains(&self.tabs[index].path) {
                self.read(index);
            }
        }
    }

    fn list_around(&mut self, path: &Path) {
        if let Some(folder) = path.parent().filter(|folder| self.tree.is_listed(folder)) {
            self.list(folder.to_path_buf());
        }
    }

    /// Closes the tabs of files that are now in the trash, except those with unsaved edits.
    fn tabs_gone(&mut self, path: &Path) {
        let gone = |tab: &Tab| tab.path.starts_with(path) && !tab.is_changed();
        while let Some(index) = self.tabs.iter().position(gone) {
            self.close_tab(index);
        }
    }

    pub(crate) fn run(&mut self, command: Command) {
        self.overlay = Overlay::None;
        match command {
            Command::QuickOpen => {
                self.jobs.run(Job::Index(self.root().to_path_buf()));
                self.show_palette(PaletteKind::Files);
            }
            Command::Palette => self.show_palette(PaletteKind::Commands),
            Command::OpenRecent => self.show_palette(PaletteKind::Recent),
            Command::OpenFolder => self.pick_folder(),
            Command::NewFile | Command::NewFolder => {
                let folder = self.tree.target_folder();
                self.show_dialog(Dialog::new_entry(folder, command == Command::NewFolder));
            }
            Command::Rename => {
                if let Some(path) = self.tree.selected().map(Path::to_path_buf) {
                    self.show_dialog(Dialog::rename(path));
                }
            }
            Command::Delete => {
                if let Some(path) = self.tree.selected().map(Path::to_path_buf) {
                    let is_folder = self.tree.is_folder(&path);
                    self.show_dialog(Dialog::delete(path, is_folder));
                }
            }
            Command::Refresh => {
                self.list_all();
                self.jobs.run(Job::FindAgents);
                for index in 0..self.tabs.len() {
                    self.read(index);
                }
            }
            Command::CloseTab if self.changes.diff_shown => self.changes.close_diff(),
            Command::CloseTab => self.ask_to_close(self.active),
            Command::NextTab if !self.tabs.is_empty() => {
                self.show_tab((self.active + 1) % self.tabs.len());
            }
            Command::PreviousTab if !self.tabs.is_empty() => {
                self.show_tab((self.active + self.tabs.len() - 1) % self.tabs.len());
            }
            Command::NextTab | Command::PreviousTab => {}
            Command::FocusFiles => {
                self.files.open = true;
                self.changes.open = false;
                self.focus = Focus::Files;
                if self.tree.selected_index().is_none() {
                    self.tree.move_by(0);
                }
                self.reveal_row = true;
            }
            Command::FocusEditor => self.focus = Focus::Editor,
            Command::Toggle(panel) => {
                let state = self.panel_mut(panel);
                state.open = !state.open;
                let open = state.open;
                if panel == Panel::Terminal && open {
                    self.focus_panel(panel);
                } else if !open && self.focus == Focus::Terminal(panel) {
                    self.focus = Focus::Editor;
                }
            }
            Command::Grow(panel) => self.resize(panel, self.shown_size(panel) + RESIZE_STEP),
            Command::Shrink(panel) => self.resize(panel, self.shown_size(panel) - RESIZE_STEP),
            Command::ResetPanels => {
                let fresh = FolderState::default();
                self.files = fresh.files;
                self.agents = fresh.agents;
                self.terminal = fresh.terminal;
            }
            Command::Theme(choice) => {
                self.theme_choice = choice;
                self.theme_picked = true;
                self.apply_theme();
            }
            Command::FocusPanel(panel) => self.focus_panel(panel),
            Command::NewTerminal => {
                let launch = Launch::shell(self.root());
                self.start(Panel::Terminal, launch);
            }
            Command::NextIn(panel) => {
                let group = self.group_mut(panel);
                if !group.sessions.is_empty() {
                    group.active = (group.active + 1) % group.sessions.len();
                    self.focus_panel(panel);
                }
            }
            Command::CloseIn(panel) => self.close_session(panel, self.group(panel).active),
            Command::StartAgent(agent) => self.start_agent(agent, false),
            Command::ResumeAgent(agent) => self.start_agent(agent, true),
            Command::DefaultAgent(agent) => {
                self.default_agent = agent;
                self.agent_picked = true;
            }
            Command::SendFile => self.send_file(),
            Command::Save if self.changes.diff_shown => {}
            Command::Save => self.save(self.active),
            Command::SaveAll => {
                for index in 0..self.tabs.len() {
                    if self.tabs[index].is_changed() {
                        self.save(index);
                    }
                }
            }
            Command::Find => self.show_find(false),
            Command::Replace => self.show_find(true),
            Command::FindNext => self.with_find(|find, _, document| find.step(document, false)),
            Command::FindPrevious => {
                self.with_find(|find, _, document| find.step(document, true));
            }
            Command::ReplaceOne => self.with_find(Find::replace_one),
            Command::ReplaceAll => self.with_find(|find, _, document| find.replace_all(document)),
            Command::MatchCase => self.find.exact_case = !self.find.exact_case,
            Command::SearchFolder => self.show_palette(PaletteKind::Search),
            Command::ShowChanges => {
                self.files.open = true;
                self.changes.open = true;
                self.focus = Focus::Changes;
                if self.changes.selected.is_none() {
                    self.changes.move_by(0);
                }
                self.reveal_row = true;
            }
            Command::StageAll => self.act(GitAction::Stage(self.changes.all(false))),
            Command::UnstageAll => self.act(GitAction::Unstage(self.changes.all(true))),
            Command::DiscardAll => self.ask_to_discard(self.changes.all(false)),
            Command::Commit => {
                let message = self.changes.message.trim().to_string();
                let missing = if self.changes.all(true).is_empty() {
                    Some("Stage the files for the commit first.")
                } else {
                    message
                        .is_empty()
                        .then_some("Write a message for the commit first.")
                };
                match missing {
                    Some(missing) => {
                        self.run(Command::ShowChanges);
                        self.notice = Some(missing.into());
                    }
                    // A second click must not start a second commit.
                    None if self.changes.waiting.is_empty() => {
                        self.notice = None;
                        self.act(GitAction::Commit(message));
                    }
                    None => {}
                }
            }
            Command::SwitchBranch => {
                if let Some(status) = &self.changes.status {
                    self.jobs.run(Job::Branches(status.top.clone()));
                    self.show_palette(PaletteKind::Branches);
                }
            }
        }
    }

    pub(crate) fn group(&self, panel: Panel) -> &Group {
        match panel {
            Panel::Agents => &self.agent_runs,
            _ => &self.shells,
        }
    }

    fn group_mut(&mut self, panel: Panel) -> &mut Group {
        match panel {
            Panel::Agents => &mut self.agent_runs,
            _ => &mut self.shells,
        }
    }

    /// The terminal that gets the keyboard, if one does.
    fn typed_in(&mut self) -> Option<&mut Session> {
        match (self.focus, &self.overlay) {
            (Focus::Terminal(panel), Overlay::None) => self.group_mut(panel).current_mut(),
            _ => None,
        }
    }

    fn focus_panel(&mut self, panel: Panel) {
        self.panel_mut(panel).open = true;
        self.choosing_agent = false;
        if self.group(panel).sessions.is_empty() {
            if panel == Panel::Agents {
                self.start_agent(self.default_agent, false);
            } else {
                let launch = Launch::shell(self.root());
                self.start(panel, launch);
            }
        } else {
            self.focus = Focus::Terminal(panel);
        }
    }

    fn start(&mut self, panel: Panel, launch: Launch) {
        self.panel_mut(panel).open = true;
        self.choosing_agent = false;
        self.last_session += 1;
        let name = launch.name.clone();
        let started = Session::start(
            self.last_session,
            launch,
            view::Sizes::of(self, self.window).terminal_room(panel),
            self.palette(),
            self.handle.clone(),
        );
        match started {
            Ok(session) => {
                let group = self.group_mut(panel);
                group.sessions.push(session);
                group.active = group.sessions.len() - 1;
                self.focus = Focus::Terminal(panel);
            }
            Err(error) => self.notice = Some(format!("Could not start {name}: {error}")),
        }
    }

    fn start_agent(&mut self, agent: Agent, resume: bool) {
        // Looked up again, because it may have been installed a moment ago.
        match agent.find() {
            Some(program) => {
                let launch = agent.launch(&program, self.root(), resume);
                self.start(Panel::Agents, launch);
            }
            None => {
                self.agents.open = true;
                self.choosing_agent = true;
                self.jobs.run(Job::FindAgents);
            }
        }
    }

    fn close_session(&mut self, panel: Panel, index: usize) {
        self.group_mut(panel).close(index);
        if self.group(panel).sessions.is_empty() && self.focus == Focus::Terminal(panel) {
            self.focus = Focus::Editor;
        }
    }

    /// Types the selected code or the path of the open file into the agent, without sending it.
    fn send_file(&mut self) {
        let selected = self.active_tab().and_then(|tab| {
            let document = tab.document()?;
            let selection = document.text.selection;
            let (start, end) = (selection.start(), selection.end());
            (!matches!(self.focus, Focus::Files | Focus::Changes) && !selection.is_empty()).then(
                || {
                    let lines = (start.line + 1, end.line + 1);
                    agents::code(self.root(), &tab.path, lines, &document.text.selected())
                },
            )
        });
        let changed = match (self.focus, &self.changes.diff) {
            (Focus::Changes, _) => self.changes.selected.as_ref(),
            (_, Some(diff)) if self.changes.diff_shown => Some(&diff.entry),
            _ => None,
        };
        let changed = changed.and_then(|entry| self.changed_path(entry));
        let path = match self.focus {
            Focus::Files => self.tree.selected(),
            _ if changed.is_some() => changed.as_deref(),
            _ => self.active_tab().map(|tab| tab.path.as_path()),
        };
        let mention = path.map(|path| agents::mention(self.root(), path));
        let Some(text) = selected.or(mention) else {
            return;
        };
        if let Some(session) = self.agent_runs.current_mut() {
            session.paste(&text);
            self.focus_panel(Panel::Agents);
        } else {
            self.notice = Some("Start an agent first.".into());
        }
    }

    fn look_at_terminals(&mut self) {
        for panel in [Panel::Terminal, Panel::Agents] {
            let group = self.group_mut(panel);
            let mut copied = None;
            for session in &mut group.sessions {
                session.take_events();
                copied = session.copied.take().or(copied);
            }
            let ended = |s: &Session| s.life == Life::Done;
            while let Some(index) = self.group(panel).sessions.iter().position(ended) {
                self.close_session(panel, index);
            }
            if let (Some(text), Some(handle)) = (copied, &self.handle) {
                handle.write_clipboard(ClipboardData::Text(text), |_| Msg::Ignore);
            }
        }
    }

    fn palette(&self) -> terminal::Palette {
        terminal::Palette::new(&self.theme, self.is_dark())
    }

    fn is_dark(&self) -> bool {
        match self.theme_choice {
            ThemeChoice::System => self.system_dark,
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
        }
    }

    fn shown_size(&self, panel: Panel) -> f32 {
        view::Sizes::of(self, self.window).get(panel)
    }

    fn resize(&mut self, panel: Panel, size: f32) {
        let state = self.panel_mut(panel);
        state.open = true;
        state.size = size.clamp(view::MIN_PANEL, view::MAX_PANEL);
    }

    fn pick_folder(&mut self) {
        if let Some(handle) = &self.handle {
            let request = FileDialogRequest::pick_folder()
                .title("Open folder")
                .directory(self.root());
            handle.open_file_dialog(request, |result| match result {
                FileDialogResult::Selected(files) => files
                    .first()
                    .and_then(|file| file.path())
                    .map_or(Msg::Ignore, |path| Msg::FolderPicked(path.to_path_buf())),
                FileDialogResult::Cancelled => Msg::Ignore,
                FileDialogResult::Error(error) => Msg::Failed(error),
            });
        }
    }

    /// Every folder has its own window, with its own title and size.
    fn open_folder(&mut self, folder: &Path) {
        if let Err(error) = (self.open_window)(folder) {
            self.notice = Some(format!("Could not open {}: {error}", folder.display()));
        }
    }

    fn show_palette(&mut self, kind: PaletteKind) {
        self.overlay = Overlay::Palette(Palette::new(kind));
        self.focus_field = true;
        self.search();
    }

    fn show_dialog(&mut self, dialog: Dialog) {
        self.focus_field = dialog.has_name();
        self.overlay = Overlay::Dialog(dialog);
    }

    /// Fills the palette with what matches its text.
    fn search(&mut self) {
        let Overlay::Palette(palette) = &mut self.overlay else {
            return;
        };
        let recent = match (&palette.kind, &self.store_file) {
            (PaletteKind::Recent, Some(file)) => Saved::load(file)
                .folders
                .into_iter()
                .map(|folder| folder.path)
                .filter(|path| path != self.tree.root() && path.is_dir())
                .collect(),
            _ => Vec::new(),
        };
        palette.fill(&self.index, &recent);
        if palette.kind == PaletteKind::Search {
            let wanted = palette.query.trim().to_string();
            if wanted.is_empty() {
                palette.show_found(Vec::new());
            } else {
                let root = self.tree.root().to_path_buf();
                self.jobs.run(Job::Search(root, wanted));
            }
        }
        self.reveal_pick = true;
    }

    fn pick(&mut self, index: usize) {
        let Overlay::Palette(palette) = &self.overlay else {
            return;
        };
        let Some(item) = palette.items.get(index) else {
            return;
        };
        let pick = item.pick.clone();
        self.overlay = Overlay::None;
        match pick {
            Pick::File(relative) => {
                let path = relative
                    .split('/')
                    .fold(self.root().to_path_buf(), |p, s| p.join(s));
                self.open_file(&path);
                self.reveal(&path);
                self.focus = Focus::Editor;
            }
            Pick::Command(command) => self.run(command),
            Pick::Place(relative, line, bytes) => {
                let path = relative
                    .split('/')
                    .fold(self.root().to_path_buf(), |p, s| p.join(s));
                self.open_file(&path);
                self.focus = Focus::Editor;
                self.go_to = Some((path, line, bytes));
            }
            Pick::Folder(path) => self.open_folder(&path),
            Pick::Branch(branch) => self.act(GitAction::Switch(branch)),
        }
    }

    /// Does what the open dialog is about. On an error the dialog stays open and shows it.
    fn confirm(&mut self) {
        let Overlay::Dialog(dialog) = &mut self.overlay else {
            return;
        };
        let result = match dialog {
            Dialog::New {
                folder,
                is_folder,
                name,
                ..
            } => files::check_name(name)
                .map_err(str::to_string)
                .and_then(|()| {
                    let path = folder.join(&*name);
                    if *is_folder {
                        files::create_folder(&path)
                    } else {
                        files::create_file(&path)
                    }
                    .map_err(|err| err.to_string())?;
                    Ok(Some((path, !*is_folder)))
                }),
            Dialog::Rename { path, name, .. } => files::check_name(name)
                .map_err(str::to_string)
                .and_then(|()| {
                    let to = path.with_file_name(&*name);
                    files::rename(path, &to).map_err(|err| err.to_string())?;
                    self.tree.rename(path, &to);
                    for tab in &mut self.tabs {
                        if let Some(new) = files::renamed(&tab.path, path, &to) {
                            let old = std::mem::replace(&mut tab.path, new);
                            if let Some(document) = tab.document_mut() {
                                if let (true, Some(drafts)) = (document.is_changed(), &self.drafts)
                                {
                                    drafts.set(&old, None);
                                }
                                document.forget_draft();
                            }
                        }
                    }
                    Ok(Some((to, false)))
                }),
            Dialog::Unsaved { path } => {
                let path = path.clone();
                self.overlay = Overlay::None;
                if let Some(index) = self.tabs.iter().position(|tab| tab.path == path) {
                    self.close_when_saved = Some(path);
                    self.save(index);
                }
                return;
            }
            Dialog::Discard(entries) => {
                let entries = std::mem::take(entries);
                self.overlay = Overlay::None;
                return self.act(GitAction::Discard(entries));
            }
            Dialog::Delete { path, .. } => {
                self.jobs.run(Job::Trash(path.clone()));
                Ok(None)
            }
        };
        match result {
            Ok(changed) => {
                self.overlay = Overlay::None;
                if let Some((path, open)) = changed {
                    self.reveal(&path);
                    self.show_when_listed = Some(path.clone());
                    self.list_around(&path);
                    if open {
                        self.open_file(&path);
                    }
                    // A tab that was still loading under the old name.
                    for index in 0..self.tabs.len() {
                        if matches!(self.tabs[index].content, Content::Loading) {
                            self.read(index);
                        }
                    }
                }
            }
            Err(problem) => dialog.set_problem(problem),
        }
    }

    fn tree_key(&mut self, key: NamedKey) {
        let page = (view::tree_height(self.window.1) / view::ROW).max(2.0) as isize - 1;
        match key {
            NamedKey::ArrowDown => self.tree.move_by(1),
            NamedKey::ArrowUp => self.tree.move_by(-1),
            NamedKey::PageDown => self.tree.move_by(page),
            NamedKey::PageUp => self.tree.move_by(-page),
            NamedKey::Home => self.tree.move_by(isize::MIN / 2),
            NamedKey::End => self.tree.move_by(isize::MAX / 2),
            NamedKey::ArrowRight => {
                let outcome = self.tree.step_in();
                self.follow(outcome);
            }
            NamedKey::ArrowLeft => self.tree.step_out(),
            NamedKey::Enter => {
                if let Some(path) = self.tree.selected().map(Path::to_path_buf) {
                    let outcome = self.tree.activate(&path);
                    self.follow(outcome);
                }
            }
            NamedKey::F2 => return self.run(Command::Rename),
            NamedKey::Delete => return self.run(Command::Delete),
            _ => return,
        }
        self.reveal_row = true;
    }

    fn terminal_key(&mut self, key: NamedKey, modifiers: ModifiersState) {
        if let Some(session) = self.typed_in() {
            session.key(key, modifiers);
        }
    }

    /// eayui handles these letters itself when they come with Ctrl. On macOS they come with
    /// Cmd, which programs in a terminal do not get.
    fn terminal_control(&mut self, letter: &str) {
        if let Some(session) = self.typed_in().filter(|_| !cfg!(target_os = "macos")) {
            session.control(letter);
        }
    }

    fn open_link(&mut self, url: &str) {
        if let Err(error) = open::that_detached(url) {
            self.notice = Some(format!("Could not open {url}: {error}"));
        }
    }

    fn prepare_terminals(&mut self, arena: &mut UiArena) {
        let palette = self.palette();
        let sizes = view::Sizes::of(self, self.window);
        let mut keys = None;
        for panel in [Panel::Terminal, Panel::Agents] {
            let focused =
                self.focus == Focus::Terminal(panel) && matches!(self.overlay, Overlay::None);
            let shown = self.panel(panel).open && !(panel == Panel::Agents && self.choosing_agent);
            if let (true, Some(session)) = (shown, self.group_mut(panel).current_mut()) {
                session.prepare(arena, sizes.terminal_room(panel), &palette, focused);
                if focused {
                    keys = Some(Action::from(Msg::FocusTerminal(panel)).id());
                }
            }
        }
        if self
            .editing()
            .is_some_and(|document| document.read_only.is_none())
        {
            keys = Some(Action::from(Msg::FocusEditor).id());
        }
        // Lets the terminal or editor have the Tab key, see `terminal::view`.
        if keys.is_some() || self.terminal_had_keys {
            arena.set_keyboard_focus_action(keys);
            arena.set_keyboard_focus_visible(false);
        }
        self.terminal_had_keys = keys.is_some();
    }

    fn editor_key(&mut self, key: NamedKey, modifiers: ModifiersState) {
        if key == NamedKey::F3 {
            let back = modifiers.shift_key();
            return self.with_find(|find, _, document| find.step(document, back));
        }
        let room = view::Sizes::of(self, self.window).code_room(self);
        let page = (room.1 / editor::view::LINE) as usize;
        if matches!(key, NamedKey::PageUp | NamedKey::PageDown) {
            self.undo_scroll = true;
        }
        if let Some(document) = self.document() {
            document.key(key, modifiers, page);
        }
    }

    fn prepare_editor(&mut self, arena: &mut UiArena) {
        if self.find.open {
            self.with_find(|_, _, _| {});
        }
        if std::mem::take(&mut self.focus_find) {
            arena.set_auto_field_text(view::FIND_FIELD, &self.find.wanted);
            arena.focus_auto_field(view::FIND_FIELD);
            arena.auto_field_select_all();
        } else if self.focus != Focus::Find || !matches!(self.overlay, Overlay::None) {
            arena.blur_auto_field(view::FIND_FIELD);
            arena.blur_auto_field(view::REPLACE_FIELD);
        }
        let room = view::Sizes::of(self, self.window).code_room(self);
        let undo_scroll = std::mem::take(&mut self.undo_scroll);
        let old = self.editor_offset;
        if self.changes.diff_shown {
            return self.prepare_diff(arena);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let id = view::editor_scroll(&tab.path);
        let go_to = self.go_to.take_if(|(path, ..)| *path == tab.path);
        match (&mut tab.content, go_to) {
            (Content::Loading, go_to) => self.go_to = go_to,
            (Content::Open(document), go_to) => {
                if let Some((_, line, bytes)) = go_to {
                    document.select(Pos::new(line, bytes.0), Pos::new(line, bytes.1));
                }
                // eayui has already scrolled for a page key when the pointer is over the file.
                if undo_scroll && old.0 == id {
                    arena.set_scroll_offset(id, old.1);
                }
                if std::mem::take(&mut document.reveal) {
                    editor::view::reveal(document, arena, id, room);
                }
                self.editor_shift = editor::view::offset(arena, id);
            }
            (Content::Problem(_), _) => {}
        }
        self.editor_offset = (id, arena.scroll_offset(id));
    }

    /// Saves and watches what the last change of the state calls for.
    fn settle(&mut self) {
        let change = Change {
            folder: FolderState {
                path: self.root().to_path_buf(),
                window: self.window,
                files: self.files,
                agents: self.agents,
                terminal: self.terminal,
                tabs: self.tabs.iter().map(|tab| tab.path.clone()).collect(),
                active_tab: self.active,
                open_folders: self.tree.open_folders().cloned().collect(),
            },
            theme: self.theme_picked.then_some(self.theme_choice),
            agent: self.agent_picked.then_some(self.default_agent),
        };
        for tab in &mut self.tabs {
            let unparsed = tab.document_mut().and_then(Document::take_unparsed);
            if let Some(unparsed) = unparsed {
                let unparsed = Unparsed(Arc::new(unparsed));
                self.jobs.run(Job::Parse(tab.path.clone(), unparsed));
            }
        }
        if let Some(drafts) = &self.drafts {
            for tab in &mut self.tabs {
                let draft = tab.document_mut().and_then(Document::take_draft);
                if let Some(draft) = draft {
                    drafts.set(&tab.path, draft);
                }
            }
        }
        if self.last_change.as_ref() != Some(&change) {
            if let Some(saver) = &self.saver {
                saver.save(change.clone());
            }
            self.last_change = Some(change);
        }
        if let Some(watch) = &mut self.watch {
            let around_tabs = self.tabs.iter().filter_map(|tab| tab.path.parent());
            watch.set_folders(
                self.tree
                    .listed()
                    .cloned()
                    .chain(around_tabs.map(Path::to_path_buf))
                    .collect(),
            );
        }
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.jobs.is_idle()
            && self.changes.waiting.is_empty()
            && self
                .tabs
                .iter()
                .all(|tab| tab.document().is_none_or(|document| document.is_idle()))
    }
}

fn terminal_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

fn is_digit(key: &str) -> bool {
    key.bytes().all(|byte| byte.is_ascii_digit())
}

impl EayApp for DesktopApp {
    type Msg = Msg;

    fn title(&self) -> &str {
        &self.title
    }

    fn window(&self) -> WindowConfig {
        WindowConfig::new()
            .size(self.window.0.into(), self.window.1.into())
            .min_size(MIN_WINDOW.0.into(), MIN_WINDOW.1.into())
    }

    fn theme(&self) -> &EayTheme {
        &self.theme
    }

    fn on_system_theme(&mut self, dark: bool) {
        self.system_dark = dark;
        self.apply_theme();
    }

    fn on_start(&mut self, handle: AppHandle) {
        self.jobs.start(handle.clone());
        self.handle = Some(handle);
        match Watch::new(self.tree.root(), self.jobs.change_reporter()) {
            Ok(watch) => self.watch = Some(watch),
            Err(error) => {
                self.notice = Some(format!("Changes on disk are not noticed: {error}"));
            }
        }
        let report = self.jobs.status_reporter();
        self.changes.watch = Some(GitWatch::new(self.root().to_path_buf(), report));
        self.settle();
        self.run(Command::Refresh);
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            // Comes often, and nothing that is saved depends on it.
            Msg::Terminals => return self.look_at_terminals(),
            Msg::Wake => self.take_results(),
            Msg::Run(command) => self.run(command),
            Msg::Row(path) => {
                self.focus = Focus::Files;
                let outcome = self.tree.activate(&path);
                self.follow(outcome);
            }
            Msg::RowMenu(path) => {
                self.focus = Focus::Files;
                self.tree.select(&path);
                self.show_palette(PaletteKind::FileActions(view::name_of(&path)));
            }
            Msg::Tab(index) => {
                self.show_tab(index.min(self.tabs.len().saturating_sub(1)));
                self.focus = Focus::Editor;
            }
            Msg::CloseTab(index) => self.ask_to_close(index),
            Msg::Change(entry) => {
                self.focus = Focus::Changes;
                self.show_change(entry);
            }
            Msg::Stage(entry) if entry.staged => self.act(GitAction::Unstage(vec![entry])),
            Msg::Stage(entry) => self.act(GitAction::Stage(vec![entry])),
            Msg::Discard(entry) => self.ask_to_discard(vec![entry]),
            Msg::OpenChanged(entry) => self.open_changed(&entry),
            Msg::DiffTab => {
                self.changes.diff_shown = self.changes.diff.is_some();
                self.focus = Focus::Editor;
            }
            Msg::CloseDiff => self.changes.close_diff(),
            Msg::DropEdits => {
                if let Overlay::Dialog(Dialog::Unsaved { path }) = &self.overlay {
                    let path = path.clone();
                    self.overlay = Overlay::None;
                    if let Some(index) = self.tabs.iter().position(|tab| tab.path == path) {
                        self.close_tab(index);
                    }
                }
            }
            Msg::UseDisk => {
                if let Some(document) = self.document() {
                    document.use_disk();
                }
            }
            Msg::KeepMine => {
                if let Some(document) = self.document() {
                    document.keep_mine();
                }
            }
            Msg::CloseFind => self.close_find(),
            Msg::EditorTab => self.editor_key(NamedKey::Tab, ModifiersState::empty()),
            Msg::EditorBackTab => self.editor_key(NamedKey::Tab, ModifiersState::SHIFT),
            Msg::FocusEditor => self.focus = Focus::Editor,
            Msg::Pick(index) => self.pick(index),
            Msg::Dismiss => self.overlay = Overlay::None,
            Msg::Confirm => self.confirm(),
            Msg::FolderPicked(path) => self.open_folder(&path),
            Msg::Failed(error) => self.notice = Some(error),
            Msg::FocusTerminal(panel) => self.focus = Focus::Terminal(panel),
            Msg::TabKey(_) => self.terminal_key(NamedKey::Tab, ModifiersState::empty()),
            Msg::BackTabKey(_) => self.terminal_key(NamedKey::Tab, ModifiersState::SHIFT),
            Msg::PanelTab(panel, index) => {
                self.group_mut(panel).active = index;
                self.focus_panel(panel);
            }
            Msg::ClosePanelTab(panel, index) => self.close_session(panel, index),
            Msg::ChooseAgent => {
                self.choosing_agent = true;
                self.jobs.run(Job::FindAgents);
            }
            Msg::InstallAgent(agent) => self.open_link(agent.install_page()),
            Msg::Resize(_) | Msg::Pointer(_) | Msg::EditorPointer | Msg::Ignore => {}
        }
        self.settle();
    }

    /// `x` and `y` go from 0 to 1 across the terminal's text or the editor.
    fn on_drag(&mut self, msg: Msg, x: f32, y: f32) {
        if msg == Msg::EditorPointer {
            self.focus = Focus::Editor;
            let room = view::Sizes::of(self, self.window).code_room(self);
            let shift = self.editor_shift;
            if let Some(document) = self.document() {
                let (line, column) = editor::view::place_at(document, shift, room, (x, y));
                document.pointer(line, column);
                // Keeps scrolling while the pointer is at an edge.
                document.reveal = !(0.01..=0.99).contains(&y);
            }
            return;
        }
        if let Msg::Pointer(panel) = msg {
            self.focus = Focus::Terminal(panel);
            if let Some(session) = self.group_mut(panel).current_mut() {
                session.pointer(x, y);
            }
        }
    }

    fn on_drag_end(&mut self, msg: Msg) {
        if let (Msg::EditorPointer, Some(document)) = (&msg, self.document()) {
            document.pointer_up();
        }
        if let Msg::Pointer(panel) = msg {
            let session = self.group_mut(panel).current_mut();
            if let Some(link) = session.and_then(Session::pointer_up) {
                self.open_link(&link);
            }
        }
        self.drag_from = None;
        self.settle();
    }

    fn on_field_focus(&mut self, field: u64, focused: bool) {
        if focused && matches!(field, view::FIND_FIELD | view::REPLACE_FIELD) {
            self.focus = Focus::Find;
        } else if focused && field == changes_view::MESSAGE_FIELD {
            self.focus = Focus::Message;
        }
    }

    fn on_field_change(&mut self, field: u64, text: &str) {
        match field {
            view::FIND_FIELD => {
                self.find.wanted = text.to_string();
                return;
            }
            view::REPLACE_FIELD => {
                self.find.new = text.to_string();
                return;
            }
            changes_view::MESSAGE_FIELD => {
                self.changes.message = text.to_string();
                return;
            }
            _ => {}
        }
        match &mut self.overlay {
            Overlay::Palette(palette) => {
                palette.query = text.to_string();
                self.search();
            }
            Overlay::Dialog(dialog) => dialog.set_name(text),
            Overlay::None => {}
        }
    }

    fn on_field_submit(&mut self, field: u64) {
        match field {
            view::FIND_FIELD => return self.run(Command::FindNext),
            view::REPLACE_FIELD => {
                self.run(Command::ReplaceOne);
                return self.settle();
            }
            _ => {}
        }
        match &self.overlay {
            Overlay::Palette(palette) => self.pick(palette.selected),
            Overlay::Dialog(_) => self.confirm(),
            Overlay::None => {}
        }
        self.settle();
    }

    fn on_text_input(&mut self, text: &str) {
        if let Some(session) = self.typed_in() {
            session.type_text(text);
        } else if let Some(document) = self.editing() {
            document.edit(|edited| edited.type_text(text));
            self.settle();
        }
    }

    fn on_paste(&mut self, text: &str) {
        if let Some(session) = self.typed_in() {
            session.paste(text);
        } else if let Some(document) = self.editing() {
            document.edit(|edited| edited.paste(text));
            self.settle();
        }
    }

    fn on_copy(&mut self) -> Option<String> {
        if let Some(document) = self.editing() {
            return Some(document.text.copy());
        }
        let session = self.typed_in()?;
        let text = session.take_selection();
        if text.is_none() {
            self.terminal_control("c");
        }
        text
    }

    fn on_cut(&mut self) -> Option<String> {
        if let Some(document) = self.editing() {
            let mut text = None;
            document.edit(|edited| text = Some(edited.cut()));
            self.settle();
            return text;
        }
        self.terminal_control("x");
        None
    }

    fn on_select_all(&mut self) {
        if let Some(document) = self.editing() {
            return document.text.select_all();
        }
        self.terminal_control("a");
    }

    fn on_undo(&mut self, redo: bool) {
        if let Some(document) = self.editing() {
            document.edit(if redo { Text::redo } else { Text::undo });
            return self.settle();
        }
        self.terminal_control(if redo { "y" } else { "z" });
    }

    fn on_key_named(&mut self, key: NamedKey, modifiers: ModifiersState) {
        match &mut self.overlay {
            Overlay::Palette(palette) => match key {
                NamedKey::Escape => self.overlay = Overlay::None,
                NamedKey::ArrowDown => {
                    palette.move_by(1);
                    self.reveal_pick = true;
                }
                NamedKey::ArrowUp => {
                    palette.move_by(-1);
                    self.reveal_pick = true;
                }
                NamedKey::Enter => {
                    let selected = palette.selected;
                    self.pick(selected);
                }
                _ => {}
            },
            Overlay::Dialog(_) => match key {
                NamedKey::Escape => self.overlay = Overlay::None,
                NamedKey::Enter => self.confirm(),
                _ => {}
            },
            Overlay::None => match (key, self.focus) {
                (_, Focus::Terminal(_)) if self.typed_in().is_some() => {
                    return self.terminal_key(key, modifiers);
                }
                (NamedKey::Escape, Focus::Find) => self.close_find(),
                (NamedKey::Escape, Focus::Editor) if self.find.open => self.close_find(),
                (NamedKey::Escape, _) => self.notice = None,
                (NamedKey::ArrowDown | NamedKey::Enter, Focus::Find) => {
                    self.run(Command::FindNext);
                }
                (NamedKey::ArrowUp, Focus::Find) => self.run(Command::FindPrevious),
                (_, Focus::Editor) if self.changes.diff_shown => self.diff_key(key),
                (_, Focus::Changes) => self.change_key(key),
                (NamedKey::F3, _) | (_, Focus::Editor) => self.editor_key(key, modifiers),
                (_, Focus::Files) => self.tree_key(key),
                (_, Focus::Find | Focus::Message | Focus::Terminal(_)) => {}
            },
        }
        self.settle();
    }

    fn on_key_char(&mut self, key: &str, modifiers: ModifiersState) {
        // An open dialog has to be answered first. The palette may be swapped for another.
        if matches!(self.overlay, Overlay::Dialog(_)) {
            return;
        }
        // Programs in a terminal need Ctrl with a letter. eay-code keeps Ctrl+Shift there.
        if self.typed_in().is_some() && modifiers == ModifiersState::CONTROL {
            if let Some(session) = self.typed_in().filter(|_| !is_digit(key)) {
                return session.control(key);
            }
        }
        if let Some(command) = commands::for_key(key, modifiers) {
            self.run(command);
        } else if let (true, Ok(number @ 1..=9)) = (
            eayui_core::is_primary_modifier(modifiers) && !modifiers.alt_key(),
            key.parse::<usize>(),
        ) {
            if number <= self.tabs.len() {
                self.show_tab(number - 1);
                self.focus = Focus::Editor;
            }
        }
        self.settle();
    }

    fn on_frame(&mut self, arena: &mut UiArena, _theme: &EayTheme) {
        let window = (arena.viewport_width, arena.viewport_height);
        if window != self.window && window.0 >= 1.0 && window.1 >= 1.0 {
            self.window = window;
            self.settle();
        }
        for panel in Panel::ALL {
            if let Some(drag) = arena.dragging(Msg::Resize(panel)) {
                let shown = self.shown_size(panel);
                let from = *self.drag_from.get_or_insert(shown);
                let (dx, dy) = drag.delta();
                self.resize(
                    panel,
                    from + match panel {
                        Panel::Files => dx,
                        Panel::Agents => -dx,
                        Panel::Terminal => -dy,
                    },
                );
            }
        }
        self.prepare_terminals(arena);
        if std::mem::take(&mut self.focus_field) {
            arena.focus_auto_field(view::FIELD);
        } else if matches!(self.overlay, Overlay::None) {
            // A field that is gone would still take keys such as Delete.
            arena.blur_auto_field(view::FIELD);
        }
        if std::mem::take(&mut self.reveal_row) {
            // Enter now belongs to the tree and no longer to a button reached with Tab.
            arena.set_keyboard_focus_visible(false);
            if self.changes.open {
                if let Some(index) = self.changes.selected_index() {
                    let height = changes_view::list_height(window.1);
                    let list = changes_view::LIST_SCROLL;
                    virtual_reveal(arena, list, index, view::ROW, 0.0, height);
                }
            } else if let Some(index) = self.tree.selected_index() {
                let height = view::tree_height(window.1);
                virtual_reveal(arena, view::TREE_SCROLL, index, view::ROW, 0.0, height);
            }
        }
        if std::mem::take(&mut self.reveal_pick) {
            if let Overlay::Palette(palette) = &self.overlay {
                let (row, height) = (
                    view::PICK,
                    view::picks_height(palette.items.len(), window.1),
                );
                virtual_reveal(
                    arena,
                    view::PICKS_SCROLL,
                    palette.selected,
                    row,
                    0.0,
                    height,
                );
            }
        }
        if self.focus != Focus::Message || !matches!(self.overlay, Overlay::None) {
            arena.blur_auto_field(changes_view::MESSAGE_FIELD);
        }
        self.prepare_editor(arena);
    }

    fn view(&self, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
        view::window(self, arena, theme)
    }
}
