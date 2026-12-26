//! Drives the whole window the way a user does, without a screen.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eayui_core::app::TestHarness;
use eayui_core::{AccessRole, EayApp, ModifiersState, NamedKey};

use crate::agents::Agent;
use crate::app::DesktopApp;
use crate::commands::Panel;
use crate::overlay::Overlay;
use crate::store::{Saved, ThemeChoice};

const CTRL: ModifiersState = if cfg!(target_os = "macos") {
    ModifiersState::SUPER
} else {
    ModifiersState::CONTROL
};

struct Window {
    ui: TestHarness<DesktopApp>,
    opened: Rc<RefCell<Vec<PathBuf>>>,
}

impl Window {
    fn open(folder: &Path, store: Option<PathBuf>) -> Self {
        let opened = Rc::new(RefCell::new(Vec::new()));
        let log = opened.clone();
        let app = DesktopApp::new(
            folder,
            store,
            Box::new(move |path| {
                log.borrow_mut().push(path.to_path_buf());
                Ok(())
            }),
        );
        let mut ui = TestHarness::with_size(app, 1280.0, 800.0);
        let handle = ui.handle();
        ui.app_mut().on_start(handle);
        let mut window = Self { ui, opened };
        window.wait("the first listing", |w| w.ui.app().is_idle());
        window
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        loop {
            self.ui.deliver_messages();
            if done(self) {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no {what}, but {:?}, and in the terminal:\n{}",
                self.ui.app().notice,
                terminal_text(self, Panel::Terminal)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        self.ui.render();
    }

    /// Waits until the shell has nothing more to say. It drops keys that come too early.
    fn wait_for_shell(&mut self) {
        let started = Instant::now();
        let mut last = (String::new(), Instant::now());
        loop {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the shell keeps writing:\n{}",
                last.0
            );
            self.ui.deliver_messages();
            self.ui.render();
            let text = terminal_text(self, Panel::Terminal);
            if text != last.0 {
                last = (text, Instant::now());
            } else if last.1.elapsed() > Duration::from_millis(700) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn settle(&mut self) {
        self.wait("end of the background work", |w| w.ui.app().is_idle());
    }

    fn key(&mut self, key: NamedKey) {
        self.ui.press_key(key);
        self.settle();
    }

    fn ctrl(&mut self, letter: &str) {
        self.ui.press_shortcut(letter, CTRL);
        self.settle();
    }

    fn ctrl_shift(&mut self, letter: &str) {
        self.ui.press_shortcut(letter, CTRL | ModifiersState::SHIFT);
        self.settle();
    }

    fn write(&mut self, text: &str) {
        self.ui.type_text(text);
        self.settle();
    }

    fn command(&mut self, name: &str) {
        self.ctrl_shift("p");
        self.write(name);
        self.key(NamedKey::Enter);
    }

    fn shows(&self, text: &str) -> bool {
        self.ui.texts().iter().any(|shown| shown == text)
    }

    /// The text of the open file.
    fn code(&self) -> String {
        let tab = self.ui.app().active_tab();
        let document = tab.and_then(|tab| tab.document());
        document.map_or_else(String::new, |document| document.text.lines().join("\n"))
    }

    fn open_file(&mut self, name: &str) {
        self.ctrl("p");
        self.write(name);
        self.key(NamedKey::Enter);
    }

    fn tree(&self) -> Vec<String> {
        let rows = self.ui.app().tree.rows();
        rows.iter().map(|row| row.name.clone()).collect()
    }

    fn tabs(&self) -> Vec<String> {
        self.ui.app().tabs.iter().map(|tab| tab.name()).collect()
    }
}

fn sample() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(dir.path().join("notes.txt"), "remember the milk\n").unwrap();
    dir
}

/// Without links in the path, which is how the command line passes it on.
fn root(dir: &tempfile::TempDir) -> PathBuf {
    dunce::canonicalize(dir.path()).unwrap()
}

#[test]
fn files_open_with_the_keyboard_only() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    assert_eq!(window.tree(), ["src", "notes.txt"]);
    window.key(NamedKey::ArrowDown);
    window.key(NamedKey::ArrowRight);
    assert_eq!(window.tree(), ["src", "main.rs", "notes.txt"]);
    window.key(NamedKey::ArrowDown);
    window.key(NamedKey::Enter);
    assert_eq!(window.tabs(), ["main.rs"]);
    assert!(window.code().starts_with("fn main() {}"));
    window.ctrl("w");
    assert_eq!(window.tabs(), [""; 0]);
}

#[test]
fn files_open_with_the_mouse() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    assert!(window.ui.click("src"));
    window.settle();
    assert!(window.ui.click("main.rs"));
    window.settle();
    assert!(window.ui.click("notes.txt"));
    window.settle();
    assert_eq!(window.tabs(), ["main.rs", "notes.txt"]);
    assert!(window.code().starts_with("remember the milk"));
    assert!(window.ui.click("Close main.rs"));
    assert_eq!(window.tabs(), ["notes.txt"]);
    assert!(window.code().starts_with("remember the milk"));
}

#[test]
fn quick_open_finds_a_file_by_name() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.ctrl("p");
    window.write("main");
    window.key(NamedKey::Enter);
    assert_eq!(window.tabs(), ["main.rs"]);
    // It also shows where the file is.
    assert_eq!(window.tree(), ["src", "main.rs", "notes.txt"]);
    assert!(matches!(window.ui.app().overlay, Overlay::None));
}

/// Text alone does not prove that the user can see it.
#[test]
fn the_palette_and_dialogs_show_their_content() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    for (key, role) in [
        ("p", AccessRole::MenuItem),
        ("p", AccessRole::TextInput),
        ("n", AccessRole::TextInput),
    ] {
        window.ctrl(key);
        let nodes = window.ui.find_by_role(role);
        let dialog = window.ui.find_by_role(AccessRole::Dialog)[0];
        let outer = window.ui.node_bounds(dialog).unwrap();
        let inner = window.ui.node_bounds(nodes[0]).unwrap();
        assert!(inner.height > 20.0, "{role:?} {inner:?}");
        assert!(inner.y > outer.y && inner.y + inner.height < outer.y + outer.height);
        window.key(NamedKey::Escape);
    }
    assert!(matches!(window.ui.app().overlay, Overlay::None));
}

#[test]
fn files_are_created_renamed_and_deleted() {
    let dir = sample();
    let root = root(&dir);
    let mut window = Window::open(&root, None);
    window.ctrl("n");
    window.write("notes.txt");
    window.key(NamedKey::Enter);
    // The name is taken: the dialog stays and the file is untouched.
    assert!(matches!(window.ui.app().overlay, Overlay::Dialog(_)));
    assert_ne!(fs::read(root.join("notes.txt")).unwrap(), b"");
    window.key(NamedKey::Escape);
    assert!(matches!(window.ui.app().overlay, Overlay::None));

    window.ctrl_shift("n");
    window.write("docs");
    window.key(NamedKey::Enter);
    assert!(root.join("docs").is_dir());
    window.ctrl("n");
    window.write("a.md");
    window.key(NamedKey::Enter);
    assert!(root.join("docs/a.md").is_file(), "goes in the new folder");
    assert_eq!(window.tabs(), ["a.md"]);

    window.key(NamedKey::F2);
    window.write("x");
    window.key(NamedKey::Enter);
    assert!(root.join("docs/a.mdx").is_file());
    assert_eq!(window.tabs(), ["a.mdx"]);

    window.key(NamedKey::Delete);
    assert!(window.shows("Move a.mdx to the trash?"));
    window.key(NamedKey::Escape);
    assert!(root.join("docs/a.mdx").is_file(), "Escape keeps the file");
    window.key(NamedKey::Delete);
    window.key(NamedKey::Enter);
    assert!(!root.join("docs/a.mdx").exists());
    assert_eq!(window.tabs(), [""; 0]);
}

#[test]
fn a_renamed_folder_keeps_its_open_files() {
    let dir = sample();
    let root = root(&dir);
    let mut window = Window::open(&root, None);
    window.ctrl("p");
    window.write("main");
    window.key(NamedKey::Enter);
    window.command("go to file tree");
    window.key(NamedKey::ArrowUp);
    window.key(NamedKey::F2);
    window.write("2");
    window.key(NamedKey::Enter);
    assert_eq!(
        window.ui.app().tabs[0].path,
        root.join("src2").join("main.rs")
    );
    assert_eq!(window.tree(), ["src2", "main.rs", "notes.txt"]);
}

#[test]
fn changes_on_disk_show_up() {
    let dir = sample();
    let root = root(&dir);
    let mut window = Window::open(&root, None);
    window.ctrl("p");
    window.write("notes");
    window.key(NamedKey::Enter);
    fs::write(root.join("new.txt"), "").unwrap();
    fs::write(root.join("notes.txt"), "buy bread\n").unwrap();
    window.wait("new file in the tree", |w| {
        w.tree().contains(&"new.txt".into())
    });
    window.wait("new text", |w| w.code().starts_with("buy bread"));
    fs::remove_file(root.join("new.txt")).unwrap();
    window.wait("removal from the tree", |w| {
        !w.tree().contains(&"new.txt".into())
    });
}

#[test]
fn everything_is_remembered_per_folder() {
    let (dir, other, home) = (sample(), sample(), tempfile::tempdir().unwrap());
    let store = home.path().join("desktop.json");
    let mut window = Window::open(&root(&dir), Some(store.clone()));
    window.ctrl("p");
    window.write("main");
    window.key(NamedKey::Enter);
    window.ctrl("j");
    window.command("make files wider");
    window.command("theme: light");
    drop(window);

    let window = Window::open(&root(&other), Some(store.clone()));
    assert_eq!(window.tabs(), [""; 0]);
    assert!(window.shows("Terminal"));
    drop(window);

    let mut window = Window::open(&root(&dir), Some(store.clone()));
    assert_eq!(window.tabs(), ["main.rs"]);
    assert!(window.code().starts_with("fn main() {}"));
    assert_eq!(window.tree(), ["src", "main.rs", "notes.txt"]);
    assert!(!window.shows("Terminal"));
    let saved = Saved::load(&store);
    assert_eq!(saved.theme, ThemeChoice::Light);
    assert_eq!(saved.folder(&root(&dir)).files.size, 300.0);

    window.ctrl_shift("o");
    window.key(NamedKey::Enter);
    assert_eq!(*window.opened.borrow(), [root(&other)]);
}

#[test]
fn dragging_a_line_changes_the_panel() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    use eayui_core::app::{InputEvent as E, PointerButton};
    window.ui.send(E::PointerMove { x: 262.0, y: 300.0 });
    window.ui.send(E::PointerDown {
        button: PointerButton::Left,
    });
    for x in [270.0, 300.0, 322.0] {
        window.ui.send(E::PointerMove { x, y: 300.0 });
        window.ui.render();
    }
    window.ui.send(E::PointerUp {
        button: PointerButton::Left,
    });
    window.ui.render();
    let size = window.ui.app().panel(crate::commands::Panel::Files).size;
    assert!((size - 320.0).abs() < 1.0, "{size}");
}

/// Tab moves to a button; after that the arrow keys and Enter belong to the tree again.
#[test]
fn enter_opens_the_selected_file_after_tab_was_used() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.key(NamedKey::Tab);
    window.key(NamedKey::End);
    window.key(NamedKey::Enter);
    assert_eq!(window.tabs(), ["notes.txt"]);
}

#[test]
fn page_keys_scroll_the_open_file_by_one_page() {
    let dir = sample();
    let root = root(&dir);
    let text: String = (1..=1000).map(|n| format!("line {n}\n")).collect();
    fs::write(root.join("long.txt"), text).unwrap();
    let mut window = Window::open(&root, None);
    window.ctrl("p");
    window.write("long");
    window.key(NamedKey::Enter);
    // eayui also scrolls what is under the pointer when it sees a page key.
    window
        .ui
        .send(eayui_core::app::InputEvent::PointerMove { x: 600.0, y: 200.0 });
    let id = crate::view::editor_scroll(&root.join("long.txt"));
    window.key(NamedKey::PageDown);
    let line = |w: &Window| {
        let document = w.ui.app().active_tab().unwrap().document();
        document.unwrap().text.selection.head.line
    };
    let page = line(&window);
    assert!(page > 5 && page < 28, "{page}");
    assert!(window.ui.arena().scroll_offset(id) < 40.0);
    window.key(NamedKey::PageDown);
    assert_eq!(line(&window), 2 * page);
    window
        .ui
        .press_key_with(NamedKey::End, ModifiersState::CONTROL);
    window.settle();
    window.ui.advance(2.0);
    assert!(window.shows("1000"));
    window
        .ui
        .press_key_with(NamedKey::Home, ModifiersState::CONTROL);
    window.settle();
    assert_eq!(window.ui.arena().scroll_offset(id), 0.0);
}

#[test]
fn a_file_is_edited_and_saved() {
    let dir = sample();
    let root = root(&dir);
    fs::write(root.join("win.txt"), "one\r\ntwo\r\n").unwrap();
    let mut window = Window::open(&root, None);
    window.open_file("win");
    window.ui.type_text("first ");
    window.key(NamedKey::End);
    window.key(NamedKey::Enter);
    window.ui.type_text("new");
    window.ui.render();
    assert_eq!(window.code(), "first one\nnew\ntwo\n");
    let unsaved = window
        .ui
        .find_by_role_and_label(AccessRole::Tab, "win.txt, unsaved");
    assert!(unsaved.is_some());
    window.ctrl("s");
    let saved = fs::read_to_string(root.join("win.txt")).unwrap();
    assert_eq!(saved, "first one\r\nnew\r\ntwo\r\n");
    assert!(!window.ui.app().tabs[0].is_changed());
}

#[test]
fn closing_a_tab_with_unsaved_edits_asks_first() {
    let dir = sample();
    let root = root(&dir);
    let mut window = Window::open(&root, None);
    window.open_file("notes");
    window.ui.type_text("do not ");
    window.ctrl("w");
    assert_eq!(window.tabs(), ["notes.txt"]);
    window.key(NamedKey::Escape);
    window.ctrl("w");
    assert!(window.ui.click("Save"));
    window.settle();
    assert_eq!(window.tabs(), [""; 0]);
    let saved = || fs::read_to_string(root.join("notes.txt")).unwrap();
    assert_eq!(saved(), "do not remember the milk\n");

    window.open_file("notes");
    window.ui.type_text("x");
    window.ctrl("w");
    assert!(window.ui.click("Don't save"));
    window.settle();
    assert_eq!(window.tabs(), [""; 0]);
    assert_eq!(saved(), "do not remember the milk\n");
}

#[test]
fn edits_of_someone_else_do_not_replace_mine() {
    let dir = sample();
    let root = root(&dir);
    let notes = root.join("notes.txt");
    let mut window = Window::open(&root, None);
    window.open_file("notes");
    window.ui.type_text("mine ");
    fs::write(&notes, "theirs\n").unwrap();
    window.wait("question", |w| {
        w.ui.app().tabs[0].document().unwrap().conflict.is_some()
    });
    window.ctrl("s");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "theirs\n");
    assert!(window.ui.click("Keep my edits"));
    window.ctrl("s");
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        "mine remember the milk\n"
    );
}

#[test]
fn unsaved_edits_come_back_after_the_window_closed() {
    let (dir, home) = (sample(), tempfile::tempdir().unwrap());
    let store = home.path().join("desktop.json");
    let mut window = Window::open(&root(&dir), Some(store.clone()));
    window.open_file("notes");
    window.ui.type_text("always ");
    drop(window);
    let mut window = Window::open(&root(&dir), Some(store.clone()));
    assert_eq!(window.code(), "always remember the milk\n");
    assert!(window.ui.app().tabs[0].is_changed());
    window.ctrl_shift("s");
    drop(window);
    let drafts = fs::read_dir(home.path().join("drafts")).unwrap();
    assert_eq!(drafts.count(), 0);
}

#[test]
fn text_is_found_and_replaced() {
    let dir = sample();
    let root = root(&dir);
    fs::write(root.join("find.txt"), "cat Cat\ndog cat\n").unwrap();
    let mut window = Window::open(&root, None);
    window.open_file("find");
    window.ctrl(if cfg!(target_os = "macos") { "f" } else { "h" });
    window.write("cat");
    assert!(window.shows("3 matches"));
    window.key(NamedKey::Enter);
    assert!(window.shows("1 of 3"));
    window.command("Find: match case");
    assert!(window.shows("1 of 2"));
    window.ui.app_mut().find.new = "cow".into();
    window.command("Replace this match");
    assert_eq!(window.code(), "cow Cat\ndog cat\n");
    window.command("Find: match case");
    window.command("Replace all matches");
    assert_eq!(window.code(), "cow cow\ndog cow\n");
}

#[test]
fn a_search_in_the_folder_opens_the_place() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.ctrl_shift("f");
    window.write("the milk");
    assert!(window.shows("notes.txt:1"));
    window.key(NamedKey::Enter);
    window.ui.render();
    assert_eq!(window.tabs(), ["notes.txt"]);
    let document = window.ui.app().tabs[0].document().unwrap();
    assert_eq!(document.text.selected(), "the milk");
}

#[test]
fn ten_thousand_lines_stay_smooth() {
    let dir = sample();
    let root = root(&dir);
    let code: String = (0..10_000)
        .map(|n| format!("fn number_{n}() -> u32 {{ let x = \"{n}\"; {n} }} // end\n"))
        .collect();
    fs::write(root.join("long.rs"), code).unwrap();
    let mut window = Window::open(&root, None);
    window.open_file("long.rs");
    type Step = fn(&mut Window);
    let steps: [(&str, Step); 4] = [
        ("page down", |w| w.ui.press_key(NamedKey::PageDown)),
        ("type", |w| w.ui.type_text("x")),
        ("scroll", |w| {
            w.ui.scroll(600.0, 200.0, 0.0, -300.0);
        }),
        ("draw", |w| w.ui.render()),
    ];
    let mut times = [const { Vec::new() }; 4];
    for _ in 0..20 {
        for ((_, step), times) in steps.iter().zip(&mut times) {
            let started = Instant::now();
            step(&mut window);
            times.push(started.elapsed());
        }
    }
    for ((name, _), mut times) in steps.into_iter().zip(times) {
        times.sort();
        // Other programs can hold up a single step, but not half of them.
        let usual = times[times.len() / 2];
        println!("{name} in 10,000 lines: {usual:?}");
        assert!(usual < Duration::from_millis(150), "{name}: {usual:?}");
    }
}

/// The window thread never waits for the disk, and draws only the rows in view.
#[test]
fn fifty_thousand_files_do_not_freeze_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(&dir);
    std::thread::scope(|scope| {
        for part in 0..10 {
            let root = &root;
            scope.spawn(move || {
                for n in 0..5000 {
                    fs::write(root.join(format!("file-{part}{n:04}.txt")), "").unwrap();
                }
            });
        }
    });
    let mut slowest = Duration::ZERO;
    let mut timed = |step: &mut dyn FnMut()| {
        let started = Instant::now();
        step();
        slowest = slowest.max(started.elapsed());
    };

    let mut app = None;
    timed(&mut || app = Some(DesktopApp::new(&root, None, Box::new(|_| Ok(())))));
    let mut ui = TestHarness::with_size(app.unwrap(), 1280.0, 800.0);
    timed(&mut || {
        let handle = ui.handle();
        ui.app_mut().on_start(handle);
    });
    let started = Instant::now();
    while !ui.app().is_idle() {
        timed(&mut || ui.deliver_messages());
        timed(&mut || ui.render());
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(ui.app().tree.rows().len(), 50_000);
    timed(&mut || ui.press_key(NamedKey::End));
    timed(&mut || ui.render());
    assert!(ui
        .find_by_role_and_label(AccessRole::TreeItem, "file-94999.txt")
        .is_some());
    assert!(ui.find_by_role(AccessRole::TreeItem).len() < 200);

    timed(&mut || ui.press_shortcut("p", CTRL));
    while !ui.app().is_idle() {
        timed(&mut || ui.deliver_messages());
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    for letter in ["f", "9", "4", "9"] {
        timed(&mut || ui.type_text(letter));
    }
    println!("slowest step on the window thread: {slowest:?}");
    // Generous, because tests run unoptimised and next to each other.
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
}

/// What a panel's terminal shows.
fn terminal_text(window: &Window, panel: Panel) -> String {
    let session = window.ui.app().group(panel).current();
    session.map_or_else(String::new, |session| session.text().join("\n"))
}

#[test]
fn a_terminal_runs_commands_in_the_folder() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.ctrl_shift("j");
    window.wait("prompt", |w| {
        !terminal_text(w, Panel::Terminal).trim().is_empty()
    });
    window.write("ls src");
    window.key(NamedKey::Enter);
    window.wait("file list", |w| {
        terminal_text(w, Panel::Terminal).contains("main.rs")
    });
    window.wait("drawn text", |w| {
        w.ui.texts().iter().any(|text| text.contains("ls"))
    });

    // Ctrl with a letter goes to the program, not to the app.
    window.wait_for_shell();
    window.ui.press_shortcut("p", ModifiersState::CONTROL);
    window.settle();
    assert!(matches!(window.ui.app().overlay, Overlay::None));
    // The shell brought back an earlier command. Without a selection, this drops it.
    window.ui.press_shortcut("c", ModifiersState::CONTROL);
    window.settle();
    window.ctrl_shift("t");
    assert_eq!(window.ui.app().shells.sessions.len(), 2);
    window.ctrl_shift("p");
    assert!(!matches!(window.ui.app().overlay, Overlay::None));
    window.key(NamedKey::Escape);
    window.command("Close terminal");
    assert_eq!(window.ui.app().shells.sessions.len(), 1);

    // A program that ends well takes its tab with it.
    window.command("Go to terminal");
    window.wait_for_shell();
    window.write("exit");
    window.key(NamedKey::Enter);
    window.wait("closed tab", |w| w.ui.app().shells.sessions.is_empty());
    assert!(window.ui.click("Open a terminal"));
    assert_eq!(window.ui.app().shells.sessions.len(), 1);
}

#[test]
fn a_smaller_panel_gives_the_program_fewer_columns() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.ctrl_shift("j");
    let columns = |w: &Window| w.ui.app().shells.current().unwrap().columns();
    let before = columns(&window);
    window.command("Show or hide agents");
    let wide = columns(&window);
    assert!(wide > before);
    window.command("Show or hide agents");
    assert_eq!(columns(&window), before);
}

#[test]
fn a_missing_agent_says_how_to_install_it() {
    let dir = sample();
    let mut window = Window::open(&root(&dir), None);
    window.ui.app_mut().found_agents = Some([None, None, None]);
    window.ui.render();
    assert!(window.shows("Not installed on this computer."));
    assert!(window.shows("How to install"));
}

#[test]
fn the_default_agent_is_remembered() {
    let dir = sample();
    let store = dir.path().join("store.json");
    let mut window = Window::open(&root(&dir), Some(store.clone()));
    window.command("Default agent: Codex");
    drop(window);
    let window = Window::open(&root(&dir), Some(store));
    assert_eq!(window.ui.app().default_agent, Agent::Codex);
}

/// Like `sample`, in a repository where everything is committed.
fn repository() -> (tempfile::TempDir, PathBuf) {
    let dir = sample();
    let root = root(&dir);
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.com"],
        &["config", "commit.gpgsign", "false"],
        &["config", "core.autocrlf", "false"],
        &["add", "."],
        &["commit", "--quiet", "-m", "first"],
        &["branch", "work"],
    ] {
        git(&root, args);
    }
    (dir, root)
}

fn git(root: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    let output = command.arg("-C").arg(root).args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

impl Window {
    /// Waits until the list of changes is `expected`: the staged files, then the others.
    fn wait_for_changes(&mut self, staged: &[&str], unstaged: &[&str]) {
        self.settle();
        self.wait("the right list of changes", |w| {
            let changes = &w.ui.app().changes;
            let same = |side, expected: &[&str]| {
                let files = changes.all(side).into_iter().map(|file| file.path);
                changes.status.is_some() && files.eq(expected.iter().copied())
            };
            same(true, staged) && same(false, unstaged)
        });
    }
}

#[test]
fn changes_are_staged_and_committed() {
    let (_dir, root) = repository();
    let mut window = Window::open(&root, None);
    window.wait_for_changes(&[], &[]);
    // As an agent would, while the window is open.
    fs::write(root.join("notes.txt"), "remember the bread\n").unwrap();
    fs::write(root.join("src/new.rs"), "// new\n").unwrap();
    window.wait_for_changes(&[], &["notes.txt", "src/new.rs"]);

    window.ctrl_shift("g");
    window.key(NamedKey::Home);
    window.wait("the diff", |w| {
        w.shows("- remember the milk") && w.shows("+ remember the bread")
    });
    window.key(NamedKey::Space);
    window.wait_for_changes(&["notes.txt"], &["src/new.rs"]);
    window.command("Git: commit");
    assert!(window.shows("Write a message for the commit first."));
    assert_eq!(git(&root, &["rev-list", "--count", "HEAD"]).trim(), "1");

    let field = crate::changes_view::MESSAGE_FIELD;
    window.ui.app_mut().on_field_change(field, "Buy bread");
    window.ui.render();
    assert!(window.ui.click("Commit 1 file"));
    window.wait_for_changes(&[], &["src/new.rs"]);
    assert_eq!(
        git(&root, &["log", "-1", "--format=%s"]).trim(),
        "Buy bread"
    );
    assert_eq!(window.ui.app().changes.message, "");
    // The diff of a file that is committed has nothing to show.
    assert!(window.ui.app().changes.diff.is_none());
}

#[test]
fn discarding_asks_first_and_names_the_files() {
    let (_dir, root) = repository();
    let mut window = Window::open(&root, None);
    window.open_file("notes");
    fs::write(root.join("notes.txt"), "wrong\n").unwrap();
    fs::write(root.join("src/main.rs"), "wrong\n").unwrap();
    window.wait_for_changes(&[], &["notes.txt", "src/main.rs"]);
    window.command("Git: discard all");
    assert!(window.shows("Discard the changes to 2 files?"));
    assert!(window.shows("These changes are lost for good: notes.txt, src/main.rs."));
    window.key(NamedKey::Escape);
    assert_eq!(
        fs::read_to_string(root.join("notes.txt")).unwrap(),
        "wrong\n"
    );

    window.ctrl_shift("g");
    window.key(NamedKey::Home);
    window.key(NamedKey::Delete);
    assert!(window.shows("Discard the changes to notes.txt?"));
    // The diff behind the dialog has a button with the same name.
    window.key(NamedKey::Enter);
    window.wait_for_changes(&[], &["src/main.rs"]);
    // The open file follows.
    window.wait("the old text", |w| {
        let tab = w.ui.app().tabs[0].document().unwrap();
        tab.text.lines()[0] == "remember the milk"
    });
}

#[test]
fn the_branch_is_shown_and_switched() {
    let (_dir, root) = repository();
    let mut window = Window::open(&root, None);
    window.wait_for_changes(&[], &[]);
    assert!(window.shows("main"));
    assert!(window.ui.click("Branch main. Switch branch"));
    window.settle();
    window.write("wor");
    window.key(NamedKey::Enter);
    window.wait("the other branch", |w| w.shows("work"));
    assert_eq!(git(&root, &["branch", "--show-current"]).trim(), "work");

    // Git refuses when that would overwrite changes, and says so.
    fs::write(root.join("notes.txt"), "other\n").unwrap();
    git(&root, &["commit", "--quiet", "-am", "other"]);
    fs::write(root.join("notes.txt"), "mine\n").unwrap();
    window.wait_for_changes(&[], &["notes.txt"]);
    window.command("Git: switch branch");
    window.write("main");
    window.key(NamedKey::Enter);
    let notice = window.ui.app().notice.clone().unwrap();
    assert!(notice.contains("notes.txt"), "{notice}");
    assert_eq!(
        fs::read_to_string(root.join("notes.txt")).unwrap(),
        "mine\n"
    );
}
