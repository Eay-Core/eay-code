//! Drives the whole window the way a user does, without a screen.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eayui_core::app::TestHarness;
use eayui_core::{AccessRole, EayApp, ModifiersState, NamedKey};

use crate::agents::Agent;
use crate::app::{Content, DesktopApp};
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
            assert!(started.elapsed() < Duration::from_secs(20), "no {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.ui.render();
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
    assert!(window.shows("fn main() {}"));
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
    assert!(window.shows("remember the milk"));
    assert!(window.ui.click("Close main.rs"));
    assert_eq!(window.tabs(), ["notes.txt"]);
    assert!(window.shows("remember the milk"));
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
    window.wait(
        "new text",
        |w| matches!(&w.ui.app().tabs[0].content, Content::Lines(lines) if lines[0] == "buy bread"),
    );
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
    assert!(window.shows("fn main() {}"));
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
    let page = window.ui.arena().scroll_offset(id);
    assert!(page > 100.0 && page < 520.0, "{page}");
    window.key(NamedKey::End);
    window.ui.advance(2.0);
    assert!(window.shows("line 1000"));
    window.key(NamedKey::Home);
    assert_eq!(window.ui.arena().scroll_offset(id), 0.0);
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
    window.ctrl("p");
    assert!(matches!(window.ui.app().overlay, Overlay::None));
    // The shell brought back an earlier command. Without a selection, this drops it.
    window.ctrl("c");
    window.ctrl_shift("t");
    assert_eq!(window.ui.app().shells.sessions.len(), 2);
    window.ctrl_shift("p");
    assert!(!matches!(window.ui.app().overlay, Overlay::None));
    window.key(NamedKey::Escape);
    window.command("Close terminal");
    assert_eq!(window.ui.app().shells.sessions.len(), 1);

    // A program that ends well takes its tab with it.
    window.command("Go to terminal");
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
