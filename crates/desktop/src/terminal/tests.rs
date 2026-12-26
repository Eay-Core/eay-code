//! Runs real programs.

use std::fs;

use super::*;
use eayui_core::EayTheme;

const LONG: Duration = Duration::from_secs(20);

fn palette() -> Palette {
    Palette::new(&EayTheme::dark(), true)
}

/// A command for `cmd` on Windows and `sh` elsewhere.
fn run(folder: &Path, windows: &str, unix: &str) -> Session {
    let (program, flag, command) = if cfg!(windows) {
        ("cmd.exe", "/c", windows)
    } else {
        ("/bin/sh", "-c", unix)
    };
    let launch = Launch {
        name: "test".into(),
        program: program.into(),
        args: vec![flag.into(), command.into()],
        folder: folder.to_path_buf(),
        line_breaks: false,
        is_shell: false,
    };
    Session::start(1, launch, (800.0, 400.0), palette(), None).unwrap()
}

fn wait(session: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    let started = Instant::now();
    while !done(session) {
        assert!(
            started.elapsed() < LONG,
            "no {what}, the terminal shows {:?}",
            session.text()
        );
        std::thread::sleep(Duration::from_millis(5));
        session.take_events();
    }
}

#[test]
fn a_program_starts_in_the_folder_and_its_end_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("here.txt"), "found it").unwrap();
    let mut session = run(dir.path(), "type here.txt", "cat here.txt");
    wait(&mut session, "output", |s| {
        s.text().join("").contains("found it")
    });
    wait(&mut session, "end", |s| s.life == Life::Done);

    let mut session = run(dir.path(), "exit 3", "exit 3");
    wait(&mut session, "failure", |s| s.life == Life::Failed(Some(3)));
}

/// `exit` ends a shell with the result of the last command.
#[test]
fn leaving_a_shell_after_a_failed_command_is_not_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let launch = Launch::shell(dir.path());
    let mut session = Session::start(1, launch, (800.0, 400.0), palette(), None).unwrap();
    wait(&mut session, "prompt", |s| {
        !s.text().join("").trim().is_empty()
    });
    // Shells drop keys that come while they start.
    std::thread::sleep(Duration::from_secs(1));
    session.type_text("exit 3");
    session.key(NamedKey::Enter, ModifiersState::empty());
    wait(&mut session, "end", |s| s.life != Life::Running);
    assert_eq!(session.exit_code, Some(3));
    assert_eq!(session.life, Life::Done);
}

#[test]
fn a_flood_of_output_does_not_hold_up_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = run(
        dir.path(),
        "for /L %i in (1,1,20000) do @echo line %i of a long build log",
        "i=0; while [ $i -lt 20000 ]; do i=$((i+1)); echo line $i of a long build log; done",
    );
    let mut arena = UiArena::default();
    let (mut slowest, mut frames) = (Duration::ZERO, 0);
    let started = Instant::now();
    while session.life == Life::Running && started.elapsed() < LONG {
        let frame = Instant::now();
        session.take_events();
        session.prepare(&mut arena, (800.0, 400.0), &palette(), true);
        slowest = slowest.max(frame.elapsed());
        frames += 1;
        std::thread::sleep(Duration::from_millis(8));
    }
    println!("{frames} frames, the slowest took {slowest:?}");
    assert!(frames > 1);
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
}

/// A program in a program that adds to a file for as long as it runs.
fn heartbeat(folder: &Path) -> Session {
    run(
        folder,
        "cmd /c ping -t 127.0.0.1 > beat.txt",
        "sh -c 'while :; do echo beat; sleep 0.3; done > beat.txt'",
    )
}

fn beats(folder: &Path) -> u64 {
    fs::metadata(folder.join("beat.txt")).map_or(0, |file| file.len())
}

fn wait_for_beats(folder: &Path) {
    let started = Instant::now();
    while beats(folder) == 0 {
        assert!(started.elapsed() < LONG, "the program did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn assert_it_stops(folder: &Path) {
    std::thread::sleep(Duration::from_millis(1500));
    let before = beats(folder);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(beats(folder), before, "the program is still running");
}

#[test]
fn closing_a_terminal_ends_everything_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = heartbeat(dir.path());
    wait_for_beats(dir.path());
    drop(session);
    assert_it_stops(dir.path());
}

const APP_FOLDER: &str = "EAY_CODE_TEST_FOLDER";

/// Not a test of its own: the app that the next tests end. It has a busy and an idle terminal.
#[test]
fn app_with_terminals_open() {
    let Some(folder) = std::env::var_os(APP_FOLDER) else {
        return;
    };
    let folder = Path::new(&folder);
    let _busy = heartbeat(folder);
    let idle = Session::start(2, Launch::shell(folder), (800.0, 400.0), palette(), None).unwrap();
    wait_for_beats(folder);
    let started = Instant::now();
    while idle.text().join("").trim().is_empty() {
        assert!(started.elapsed() < LONG, "the shell did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::write(folder.join("pid.new"), idle.pid.to_string()).unwrap();
    fs::rename(folder.join("pid.new"), folder.join("pid")).unwrap();
    if folder.join("wait").exists() {
        std::thread::sleep(LONG);
    }
    std::process::exit(0);
}

fn is_running(pid: &str) -> bool {
    let (program, args) = if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let list = ["/NH", "/FO", "CSV", "/FI"].map(str::to_string);
        ("tasklist", [list.to_vec(), vec![filter]].concat())
    } else {
        ("ps", vec!["-p".to_string(), pid.to_string()])
    };
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains(pid)
}

fn end_the_app(kill: bool) {
    let dir = tempfile::tempdir().unwrap();
    if kill {
        fs::write(dir.path().join("wait"), "").unwrap();
    }
    let mut app = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "terminal::tests::app_with_terminals_open"])
        .env(APP_FOLDER, dir.path())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let pid = loop {
        if let Ok(pid) = fs::read_to_string(dir.path().join("pid")) {
            break pid;
        }
        assert!(started.elapsed() < 2 * LONG, "the app did not start");
        std::thread::sleep(Duration::from_millis(20));
    };
    if kill {
        assert!(is_running(&pid));
        app.kill().unwrap();
    }
    app.wait().unwrap();
    assert_it_stops(dir.path());
    assert!(!is_running(&pid), "the idle shell is still running");
}

#[test]
fn closing_the_app_ends_everything_in_its_terminals() {
    end_the_app(false);
}

#[test]
fn killing_the_app_ends_everything_in_its_terminals() {
    end_the_app(true);
}

#[test]
fn text_can_be_selected_and_copied() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = run(dir.path(), "echo one two& pause", "echo one two; read x");
    wait(&mut session, "output", |s| s.text()[0] == "one two");
    let at = |session: &Session, column: f32| {
        (column / session.size.0 as f32, 0.5 / session.size.1 as f32)
    };
    let (start, end) = (at(&session, 0.1), at(&session, 2.9));
    session.pointer(start.0, start.1);
    session.pointer(end.0, end.1);
    assert_eq!(session.pointer_up(), None);
    assert_eq!(session.take_selection().as_deref(), Some("one"));
    assert_eq!(session.take_selection(), None);

    // Two clicks select a word.
    let word = at(&session, 5.5);
    for _ in 0..2 {
        session.pointer(word.0, word.1);
        session.pointer_up();
    }
    assert_eq!(session.take_selection().as_deref(), Some("two"));
}
