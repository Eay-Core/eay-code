//! Programs that run in a terminal: a pseudo terminal, the emulator that understands their
//! output, and what the user does with them.

#[cfg(windows)]
mod job;
mod keys;
mod screen;
pub mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg as LoopMsg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{viewport_to_point, Config, Term, TermMode};
use alacritty_terminal::tty;
use eayui_core::app::AppHandle;
use eayui_core::{ModifiersState, NamedKey, ScrollId, UiArena};

use crate::app::Msg;
use keys::Mouse;
use screen::Screen;
pub use screen::{is_in_mono_font, Palette};

/// Size of one cell: JetBrains Mono at 13 px.
pub const FONT: f32 = 13.0;
pub const CELL: (f32, f32) = (7.8, 18.0);
/// Space around the text.
pub const PAD: f32 = 8.0;
/// Presses closer together than this select a word, then a line.
const MULTI_CLICK: Duration = Duration::from_millis(400);
/// Room to scroll in each direction for programs that handle the wheel themselves.
const WHEEL_ROOM: f32 = 4000.0;

#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// Shown on the tab until the program sets a title.
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub folder: PathBuf,
    /// Shift+Enter types a line break. Claude Code and Codex know it, shells do not.
    pub line_breaks: bool,
    /// A shell that the user leaves ends with the result of the last command, which says nothing
    /// about the shell itself.
    pub is_shell: bool,
}

impl Launch {
    pub fn shell(folder: &Path) -> Self {
        let program = if cfg!(windows) {
            ["pwsh", "powershell"]
                .iter()
                .find_map(|name| which::which(name).ok())
                .unwrap_or_else(|| "cmd.exe".into())
        } else {
            std::env::var_os("SHELL").map_or_else(|| "/bin/sh".into(), PathBuf::from)
        };
        Self {
            name: program.file_stem().map_or_else(
                || "Shell".to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            program,
            folder: folder.to_path_buf(),
            is_shell: true,
            ..Self::default()
        }
    }

    fn options(&self) -> tty::Options {
        let mut program = self.program.to_string_lossy().into_owned();
        let mut args = self.args.clone();
        if cfg!(windows) {
            // Windows starts scripts such as `claude.cmd` only through cmd.exe.
            let script = self.program.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat")
            });
            if script {
                args.splice(0..0, ["/d".into(), "/c".into(), program]);
                program = "cmd.exe".into();
            } else if program.contains(' ') {
                program = format!("\"{program}\"");
            }
        }
        tty::Options {
            shell: Some(tty::Shell::new(program, args)),
            working_directory: Some(self.folder.clone()),
            drain_on_exit: true,
            env: HashMap::from(
                [
                    ("TERM", "xterm-256color"),
                    ("COLORTERM", "truecolor"),
                    ("TERM_PROGRAM", "eay-code"),
                ]
                .map(|(name, value)| (name.to_string(), value.to_string())),
            ),
            #[cfg(windows)]
            escape_args: true,
        }
    }
}

/// Columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Size(usize, usize);

impl Size {
    fn fitting(width: f32, height: f32) -> Self {
        let cells = |room: f32, cell: f32| ((room - 2.0 * PAD) / cell).floor().max(2.0) as usize;
        Self(
            cells(width, CELL.0).min(1000),
            cells(height, CELL.1).min(1000),
        )
    }

    fn for_program(self) -> WindowSize {
        WindowSize {
            num_cols: self.0 as u16,
            num_lines: self.1 as u16,
            cell_width: CELL.0.round() as u16,
            cell_height: CELL.1 as u16,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }

    fn screen_lines(&self) -> usize {
        self.1
    }

    fn columns(&self) -> usize {
        self.0
    }
}

/// Brings news from the terminal's thread to the window. New output is announced once until the
/// window has looked at it, so a flood of output cannot flood the window with messages.
#[derive(Clone)]
struct Reporter {
    events: Sender<Event>,
    fresh: Arc<AtomicBool>,
    handle: Option<AppHandle>,
}

impl EventListener for Reporter {
    fn send_event(&self, event: Event) {
        let news = match event {
            Event::Wakeup => !self.fresh.swap(true, Ordering::AcqRel),
            Event::MouseCursorDirty | Event::CursorBlinkingChange | Event::Bell => false,
            event => self.events.send(event).is_ok(),
        };
        if let (true, Some(handle)) = (news, &self.handle) {
            handle.dispatch(Msg::Terminals);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Running,
    /// The program ended well, so its tab can go.
    Done,
    /// The program failed. Its last words stay on screen.
    Failed(Option<i32>),
}

struct Press {
    at: Point<usize>,
    when: Instant,
    clicks: u8,
    held: bool,
}

pub struct Session {
    pub id: u64,
    launch: Launch,
    title: Option<String>,
    pub life: Life,
    term: Arc<FairMutex<Term<Reporter>>>,
    program: EventLoopSender,
    events: Receiver<Event>,
    fresh: Arc<AtomicBool>,
    size: Size,
    palette: Palette,
    focused: bool,
    screen: Screen,
    press: Option<Press>,
    scroll: ScrollState,
    exit_code: Option<i32>,
    /// The user has typed something.
    typed: bool,
    /// Text that the program asks to copy.
    pub copied: Option<String>,
    /// Ends what is left of the program when the session goes.
    #[cfg(windows)]
    _job: job::Job,
    #[cfg(test)]
    pid: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct ScrollState {
    offset: f32,
    /// The program handles the wheel itself.
    by_program: bool,
    /// Ignore the next scrolling: eayui scrolls on page keys too, which the program also gets.
    ignore: bool,
}

impl Session {
    pub fn start(
        id: u64,
        launch: Launch,
        room: (f32, f32),
        palette: Palette,
        handle: Option<AppHandle>,
    ) -> std::io::Result<Self> {
        let size = Size::fitting(room.0, room.1);
        let (events, incoming) = channel();
        let fresh = Arc::new(AtomicBool::new(true));
        let reporter = Reporter {
            events,
            fresh: fresh.clone(),
            handle,
        };
        let pty = tty::new(&launch.options(), size.for_program(), id)?;
        #[cfg(all(test, windows))]
        let pid = pty.child_watcher().pid().map_or(0, u32::from);
        #[cfg(all(test, not(windows)))]
        let pid = pty.child().id();
        #[cfg(windows)]
        let job = job::Job::with(pty.child_watcher().raw_handle())?;
        let term = Term::new(Config::default(), &size, reporter.clone());
        let term = Arc::new(FairMutex::new(term));
        let event_loop = EventLoop::new(term.clone(), reporter, pty, true, false)?;
        let program = event_loop.channel();
        event_loop.spawn();
        Ok(Self {
            id,
            launch,
            title: None,
            life: Life::Running,
            term,
            program,
            events: incoming,
            fresh,
            size,
            palette,
            focused: false,
            screen: Screen::default(),
            press: None,
            scroll: ScrollState::default(),
            exit_code: None,
            typed: false,
            copied: None,
            #[cfg(windows)]
            _job: job,
            #[cfg(test)]
            pid,
        })
    }

    pub fn name(&self) -> &str {
        match self.title.as_deref().map(str::trim) {
            // Shells on Windows use their own path as the title, which says nothing.
            Some(title) if !title.is_empty() && !title.to_lowercase().ends_with(".exe") => title,
            _ => &self.launch.name,
        }
    }

    pub fn scroll_id(&self) -> ScrollId {
        0x7E12_0000_0000 + self.id
    }

    fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() && self.life == Life::Running {
            let _ = self.program.send(LoopMsg::Input(bytes.into()));
        }
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// What the user types goes to the program, and shows the newest output.
    fn type_bytes(&mut self, bytes: Vec<u8>) {
        self.typed = true;
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.look_again();
        self.send(bytes);
    }

    pub fn type_text(&mut self, text: &str) {
        self.type_bytes(text.as_bytes().to_vec());
    }

    pub fn paste(&mut self, text: &str) {
        let mode = self.mode();
        self.type_bytes(keys::paste(text, mode));
    }

    pub fn control(&mut self, key: &str) {
        if let Some(bytes) = keys::control(key) {
            self.type_bytes(bytes);
        }
    }

    pub fn key(&mut self, key: NamedKey, mods: ModifiersState) {
        let mode = self.mode();
        let paging = matches!(key, NamedKey::PageUp | NamedKey::PageDown);
        self.scroll.ignore = paging;
        if paging && mods == ModifiersState::SHIFT && !mode.contains(TermMode::ALT_SCREEN) {
            self.term.lock().scroll_display(if key == NamedKey::PageUp {
                Scroll::PageUp
            } else {
                Scroll::PageDown
            });
            self.look_again();
            return;
        }
        let mods = if self.launch.line_breaks && key == NamedKey::Enter && mods.shift_key() {
            ModifiersState::ALT
        } else {
            mods
        };
        if let Some(bytes) = keys::named(key, mods, mode) {
            self.type_bytes(bytes);
        }
    }

    /// The selected text, for the clipboard. It is no longer selected afterwards.
    pub fn take_selection(&mut self) -> Option<String> {
        let mut term = self.term.lock();
        let text = term.selection_to_string().filter(|text| !text.is_empty())?;
        term.selection = None;
        drop(term);
        self.look_again();
        Some(text)
    }

    fn look_again(&self) {
        self.fresh.store(true, Ordering::Release);
    }

    /// Handles what the program asked for. Call it after [`Msg::Terminals`].
    pub fn take_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Title(title) => self.title = Some(title),
                Event::ResetTitle => self.title = None,
                Event::PtyWrite(text) => self.send(text.into_bytes()),
                Event::ColorRequest(index, answer) => {
                    let color =
                        self.term.lock().colors()[index].unwrap_or_else(|| self.palette.rgb(index));
                    self.send(answer(color).into_bytes());
                }
                Event::TextAreaSizeRequest(answer) => {
                    self.send(answer(self.size.for_program()).into_bytes());
                }
                Event::ClipboardStore(_, text) => self.copied = Some(text),
                Event::ChildExit(status) => self.exit_code = status.code(),
                Event::Exit => {
                    self.life = match self.exit_code {
                        Some(0) => Life::Done,
                        Some(_) if self.launch.is_shell && self.typed => Life::Done,
                        code => Life::Failed(code),
                    };
                    self.look_again();
                }
                // Reading the clipboard is refused: any output could ask for it.
                _ => {}
            }
        }
    }

    /// Call before each frame that shows this terminal in an area of `room`.
    pub fn prepare(
        &mut self,
        arena: &mut UiArena,
        room: (f32, f32),
        palette: &Palette,
        focused: bool,
    ) {
        let size = Size::fitting(room.0, room.1);
        if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            let _ = self.program.send(LoopMsg::Resize(size.for_program()));
            self.look_again();
        }
        if palette.back != self.palette.back || focused != self.focused {
            self.palette = palette.clone();
            self.focused = focused;
            self.look_again();
        }
        self.follow_scrolling(arena);
        if self.fresh.swap(false, Ordering::AcqRel) {
            self.screen = Screen::of(&self.term.lock(), &self.palette, focused);
        }
    }

    /// eayui scrolls an empty area behind the text. Its position decides which part of the
    /// history shows, or becomes wheel steps for programs that handle the wheel.
    fn follow_scrolling(&mut self, arena: &mut UiArena) {
        let id = self.scroll_id();
        let mut term = self.term.lock();
        let mode = *term.mode();
        let by_program = mode.intersects(TermMode::MOUSE_MODE | TermMode::ALT_SCREEN);
        let old = self.scroll;
        let offset = arena.scroll_offset(id);
        let moved = if old.ignore || by_program != old.by_program {
            0.0
        } else {
            offset - old.offset
        };
        let offset = if by_program {
            let steps = (moved / CELL.1).trunc();
            let at = |place: Point| (place.column.0, place.line.0.max(0) as usize);
            let (column, line) = self.press.as_ref().map_or_else(
                || at(term.grid().cursor.point),
                |p| (p.at.column.0, p.at.line),
            );
            let mut bytes = Vec::new();
            for _ in 0..(steps.abs() as usize).min(50) {
                let (event, arrow) = if steps < 0.0 {
                    (Mouse::WheelUp, NamedKey::ArrowUp)
                } else {
                    (Mouse::WheelDown, NamedKey::ArrowDown)
                };
                let step = keys::mouse(event, column, line, mode)
                    .or_else(|| keys::named(arrow, ModifiersState::empty(), mode));
                bytes.extend(step.into_iter().flatten());
            }
            drop(term);
            self.send(bytes);
            if by_program == old.by_program && !old.ignore {
                WHEEL_ROOM + (moved - steps * CELL.1)
            } else {
                WHEEL_ROOM
            }
        } else {
            let history = term.grid().history_size();
            if moved != 0.0 {
                let from_top = (offset / CELL.1).round().max(0.0) as usize;
                let wanted = history.saturating_sub(from_top) as i32;
                let now = term.grid().display_offset() as i32;
                if wanted != now {
                    term.scroll_display(Scroll::Delta(wanted - now));
                    self.fresh.store(true, Ordering::Release);
                }
            }
            let rows = history - term.grid().display_offset().min(history);
            let exact = rows as f32 * CELL.1;
            // Leaves small movements alone until they add up to a row.
            if moved != 0.0 && (offset - exact).abs() < CELL.1 {
                offset
            } else {
                exact
            }
        };
        arena.set_scroll_offset(id, offset);
        self.scroll = ScrollState {
            offset,
            by_program,
            ignore: false,
        };
    }

    /// Height of the area that [`Self::follow_scrolling`] watches, beyond what is visible.
    fn scroll_room(&self) -> f32 {
        if self.scroll.by_program {
            2.0 * WHEEL_ROOM
        } else {
            self.term.lock().grid().history_size() as f32 * CELL.1
        }
    }

    /// The pointer is held down at `(x, y)`, both from 0 to 1 across the text.
    pub fn pointer(&mut self, x: f32, y: f32) {
        let column = (x * self.size.0 as f32).max(0.0);
        let row = (y * self.size.1 as f32).max(0.0);
        let at = Point::new(
            (row as usize).min(self.size.1 - 1),
            Column((column as usize).min(self.size.0 - 1)),
        );
        let side = if column.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        let mut term = self.term.lock();
        let mode = *term.mode();
        let point = viewport_to_point(term.grid().display_offset(), at);
        let event = match &mut self.press {
            Some(press) if press.held => {
                if press.at == at {
                    return;
                }
                press.at = at;
                Mouse::Drag
            }
            old => {
                let now = Instant::now();
                let clicks = match old {
                    Some(old) if old.at == at && now - old.when < MULTI_CLICK => old.clicks % 3 + 1,
                    _ => 1,
                };
                *old = Some(Press {
                    at,
                    when: now,
                    clicks,
                    held: true,
                });
                Mouse::Press
            }
        };
        if mode.intersects(TermMode::MOUSE_MODE) {
            drop(term);
            if let Some(bytes) = keys::mouse(event, at.column.0, at.line, mode) {
                self.send(bytes);
            }
            return;
        }
        if event == Mouse::Drag {
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
            }
        } else {
            let kind = match self.press.as_ref().map(|press| press.clicks) {
                Some(2) => SelectionType::Semantic,
                Some(3) => SelectionType::Lines,
                _ => SelectionType::Simple,
            };
            term.selection = Some(Selection::new(kind, point, side));
        }
        drop(term);
        self.look_again();
    }

    /// The pointer was released. Returns the link that was clicked.
    pub fn pointer_up(&mut self) -> Option<String> {
        let press = self.press.as_mut().filter(|press| press.held)?;
        press.held = false;
        let (at, single) = (press.at, press.clicks == 1);
        let mut term = self.term.lock();
        let mode = *term.mode();
        if mode.intersects(TermMode::MOUSE_MODE) {
            drop(term);
            if let Some(bytes) = keys::mouse(Mouse::Release, at.column.0, at.line, mode) {
                self.send(bytes);
            }
            return None;
        }
        let nothing = term.selection.as_ref().is_none_or(Selection::is_empty);
        if nothing {
            term.selection = None;
        }
        drop(term);
        self.look_again();
        let link = self.screen.link_at(at.line, at.column.0);
        link.filter(|_| nothing && single).map(str::to_string)
    }

    #[cfg(test)]
    pub fn columns(&self) -> usize {
        self.size.0
    }

    /// The visible text, one string for each row.
    #[cfg(test)]
    pub fn text(&self) -> Vec<String> {
        let term = self.term.lock();
        (0..self.size.1)
            .map(|row| {
                let line = alacritty_terminal::index::Line(row as i32);
                let last = Column(self.size.0 - 1);
                term.bounds_to_string(Point::new(line, Column(0)), Point::new(line, last))
                    .trim_end()
                    .to_string()
            })
            .collect()
    }
}

impl Drop for Session {
    /// Ends the program. The terminal's thread then closes the pseudo terminal, which ends
    /// everything that was started in it.
    fn drop(&mut self) {
        let _ = self.program.send(LoopMsg::Shutdown);
    }
}

#[cfg(test)]
mod tests;
