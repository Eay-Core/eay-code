//! `cargo dev [folder]`: runs eay-code, and rebuilds and reopens it when its code changes.
//!
//! The app keeps running while the next version builds, and when that build fails. It remembers
//! its tabs, panels and theme by itself, so it comes back the way it was.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, SystemTime};
use std::{env, fs, io, thread};

const LOOK_EVERY: Duration = Duration::from_millis(300);
const WATCHED: [&str; 3] = ["src", "crates", "Cargo.toml"];

/// Stops the app when this program ends in an orderly way.
struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cargo dev: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("this crate is in crates/dev");
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let program = format!("eay-code{}", env::consts::EXE_SUFFIX);
    // Runs a copy, because Windows cannot replace a program that is running.
    let copy = target.join("dev").join(&program);
    fs::create_dir_all(target.join("dev"))?;
    let start = || -> io::Result<App> {
        // Windows can hold on to a program for a moment after it ends.
        let mut tries = 0;
        while let Err(error) = fs::copy(target.join("debug").join(&program), &copy) {
            tries += 1;
            if tries == 20 {
                return Err(error);
            }
            thread::sleep(LOOK_EVERY);
        }
        Command::new(&copy)
            .args(env::args_os().skip(1))
            .spawn()
            .map(App)
    };

    let mut seen = state_of(root);
    if !build(root) {
        return Err(io::Error::other("the first build failed"));
    }
    let mut app = start()?;
    println!("Watching the code. Close the app to stop.");
    loop {
        thread::sleep(LOOK_EVERY);
        if app.0.try_wait()?.is_some() {
            return Ok(());
        }
        let now = state_of(root);
        if now == seen {
            continue;
        }
        // Remembered before the build, so that a change during the build starts another one.
        seen = now;
        if build(root) {
            drop(app);
            app = start()?;
            println!("Reopened with the new code.");
        } else {
            println!("The build failed. The app that is open stays as it is.");
        }
    }
}

fn build(root: &Path) -> bool {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(root)
        .args(["build", "--package", "eay-code"])
        .status()
        .is_ok_and(|status| status.success())
}

/// Number of files and the time of the last change, so that a deleted file counts too.
fn state_of(root: &Path) -> (usize, Option<SystemTime>) {
    let mut state = (0, None);
    let mut left: Vec<PathBuf> = WATCHED.iter().map(|name| root.join(name)).collect();
    while let Some(path) = left.pop() {
        let Ok(info) = fs::metadata(&path) else {
            continue;
        };
        if info.is_dir() {
            let entries = fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(entries.map(|entry| entry.path()));
        } else {
            state.0 += 1;
            state.1 = state.1.max(info.modified().ok());
        }
    }
    state
}
