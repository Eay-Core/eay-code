//! Runs the user's own `git`, and reads what it says. Nothing here knows about eay-core.

use std::ffi::OsStr;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Programs change files without telling anyone, so `git` is asked this often.
const EVERY: Duration = Duration::from_secs(2);
/// More of a diff than this helps nobody, and would take a lot of memory.
const MAX_DIFF: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Both sides of a merge changed it.
    Conflict,
    /// New, and git does not know it yet.
    New,
}

impl Kind {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Conflict => "!",
            Self::New => "N",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Modified => "changed",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Conflict => "in conflict",
            Self::New => "new",
        }
    }

    fn from_letter(letter: u8) -> Option<Self> {
        match letter {
            b'A' => Some(Self::Added),
            b'M' | b'T' => Some(Self::Modified),
            b'D' => Some(Self::Deleted),
            b'R' | b'C' => Some(Self::Renamed),
            _ => None,
        }
    }
}

/// A changed file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileChange {
    /// Below the folder of the repository, with `/` between the parts.
    pub path: String,
    /// The name before a rename.
    pub from: Option<String>,
    pub kind: Kind,
    /// Part of the next commit.
    pub staged: bool,
}

impl FileChange {
    /// Every name that the change is about.
    fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.from.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// The folder of the repository. The open folder can be inside it.
    pub top: PathBuf,
    /// The branch, or the start of the commit when there is none.
    pub branch: String,
    pub staged: Vec<FileChange>,
    pub unstaged: Vec<FileChange>,
    /// Changes whenever one of the files does.
    print: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    Stage(Vec<FileChange>),
    Unstage(Vec<FileChange>),
    /// Undoes changes that are not staged. New files go to the trash.
    Discard(Vec<FileChange>),
    Commit(String),
    Switch(Branch),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Branch {
    pub name: String,
    /// Exists only on a server so far, and gets a branch here.
    pub remote: bool,
}

fn git(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        // File names are names, not patterns.
        .arg("--literal-pathspecs")
        // Without a terminal, git would wait for a password forever.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Runs `command` and gives back its output, or what it says went wrong.
fn run(mut command: Command, input: Option<&str>) -> Result<Vec<u8>, String> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("git did not start: {err}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // If git ended early, its own message says more than this error.
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child.wait_with_output().map_err(|err| err.to_string())?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
    let (error, text) = (said(&output.stderr), said(&output.stdout));
    Err(match (error.is_empty(), text.is_empty()) {
        (false, _) => error,
        (true, false) => text,
        _ => format!("git failed ({})", output.status),
    })
}

fn output(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = git(folder);
    // Looking must not get in the way of a git that the user or an agent runs.
    command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
    run(command, None).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// `None` if `folder` is not in a repository, or there is no git.
pub fn status(folder: &Path) -> Option<Status> {
    let top = output(folder, &["rev-parse", "--show-toplevel"]).ok()?;
    let top = PathBuf::from(top.trim_end_matches(['\r', '\n']));
    let args = [
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
    ];
    let mut status = parse_status(&output(&top, &args).ok()?);
    let mut hasher = DefaultHasher::new();
    for entry in &status.unstaged {
        if let Ok(info) = fs::symlink_metadata(top.join(&entry.path)) {
            (info.len(), info.modified().ok()).hash(&mut hasher);
        }
    }
    status.print ^= hasher.finish();
    status.top = top;
    Some(status)
}

fn parse_status(text: &str) -> Status {
    let mut status = Status::default();
    let mut commit = "";
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    status.print = hasher.finish();
    let mut parts = text.split('\0');
    while let Some(line) = parts.next() {
        let (sort, rest) = line.split_once(' ').unwrap_or((line, ""));
        // How many fields come before the name.
        let fields = match sort {
            "1" => 7,
            "2" => 8,
            "u" => 9,
            "?" => 0,
            "#" => {
                match rest.split_once(' ') {
                    Some(("branch.oid", oid)) => commit = oid.get(..7).unwrap_or(oid),
                    Some(("branch.head", "(detached)")) => status.branch = commit.to_string(),
                    Some(("branch.head", name)) => status.branch = name.to_string(),
                    _ => {}
                }
                continue;
            }
            _ => continue,
        };
        let Some(path) = rest.splitn(fields + 1, ' ').nth(fields) else {
            continue;
        };
        let from = (sort == "2").then(|| parts.next().unwrap_or("").to_string());
        let entry = |kind, staged| FileChange {
            path: path.to_string(),
            from: from.clone().filter(|_| kind == Kind::Renamed),
            kind,
            staged,
        };
        match (sort, rest.as_bytes()) {
            ("u", _) => status.unstaged.push(entry(Kind::Conflict, false)),
            ("?", _) => status.unstaged.push(entry(Kind::New, false)),
            (_, [index, tree, ..]) => {
                status
                    .staged
                    .extend(Kind::from_letter(*index).map(|kind| entry(kind, true)));
                status
                    .unstaged
                    .extend(Kind::from_letter(*tree).map(|kind| entry(kind, false)));
            }
            _ => {}
        }
    }
    status
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
    /// The start of a changed part, or a remark.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

impl Line {
    fn note(text: impl Into<String>) -> Self {
        Self {
            kind: LineKind::Note,
            old: None,
            new: None,
            text: text.into(),
        }
    }
}

pub fn diff(top: &Path, entry: &FileChange) -> Result<Vec<Line>, String> {
    let mut command = git(top);
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-c", "core.quotepath=off", "diff", "--no-color"])
        // Settings of the user can replace the diff with the output of another program.
        .args(["--no-ext-diff", "--no-textconv", "--find-renames"]);
    if entry.kind == Kind::New {
        command.args(["--no-index", "--", "/dev/null", &entry.path]);
    } else {
        if entry.staged {
            command.arg("--cached");
        }
        command.arg("--").args(entry.paths());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("git did not start: {err}"))?;
    let mut bytes = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let read = stdout.take(MAX_DIFF).read_to_end(&mut bytes);
        read.map_err(|err| err.to_string())?;
    }
    let cut = bytes.len() as u64 == MAX_DIFF;
    if cut {
        let _ = child.kill();
    }
    let _ = child.wait();
    let mut lines = parse_diff(&String::from_utf8_lossy(&bytes));
    if cut {
        lines.push(Line::note("The rest of this large change is not shown."));
    }
    Ok(lines)
}

fn parse_diff(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let (mut old, mut new) = (0, 0);
    // How many lines of the old and new file this part still has.
    let (mut old_left, mut new_left) = (0, 0);
    for line in text.split_terminator('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if old_left == 0 && new_left == 0 {
            if let Some((old_part, new_part)) = part(line) {
                (old, old_left) = old_part;
                (new, new_left) = new_part;
                lines.push(Line::note(line));
            } else if line.starts_with("Binary files ") {
                lines.push(Line::note("A binary file. Its content is not shown."));
            } else if line.starts_with('\\') {
                lines.push(Line::note("No newline at the end of the file"));
            } else if [
                "old mode",
                "new mode",
                "rename ",
                "new file",
                "deleted file",
            ]
            .iter()
            .any(|start| line.starts_with(start))
            {
                notes.push(Line::note(line));
            }
            continue;
        }
        let (kind, in_old, in_new) = match line.as_bytes().first() {
            Some(b'+') => (LineKind::Added, false, true),
            Some(b'-') => (LineKind::Removed, true, false),
            Some(b'\\') => {
                lines.push(Line::note("No newline at the end of the file"));
                continue;
            }
            _ => (LineKind::Same, true, true),
        };
        let number = |counts: bool, next: &mut usize, left: &mut usize| {
            counts.then(|| {
                *next += 1;
                *left = left.saturating_sub(1);
                *next - 1
            })
        };
        lines.push(Line {
            kind,
            old: number(in_old, &mut old, &mut old_left),
            new: number(in_new, &mut new, &mut new_left),
            // Generated files can have lines of a million characters.
            text: line
                .chars()
                .skip(1)
                .take(2000)
                .collect::<String>()
                .replace('\t', "    "),
        });
    }
    notes.extend(lines);
    notes
}

/// First line and number of lines in the old and new file, from `@@ -1,2 +3,4 @@`.
fn part(line: &str) -> Option<((usize, usize), (usize, usize))> {
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let range = |text: &str| match text.split_once(',') {
        Some((first, count)) => Some((first.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    };
    Some((range(old)?, range(new)?))
}

/// The branches here, then those that only a server has.
pub fn branches(top: &Path) -> Result<Vec<Branch>, String> {
    let format = "--format=%(refname)%00%(symref)";
    let list = output(
        top,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            format,
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let mut here = Vec::new();
    let mut remote = Vec::new();
    for line in list.lines() {
        let (name, points_to) = line.split_once('\0').unwrap_or((line, ""));
        if let Some(name) = name.strip_prefix("refs/heads/") {
            here.push(Branch {
                name: name.to_string(),
                remote: false,
            });
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            // `origin/HEAD` is another name for one of the others.
            if points_to.is_empty() {
                remote.push(Branch {
                    name: name.to_string(),
                    remote: true,
                });
            }
        }
    }
    remote.retain(|branch| {
        let short = branch.name.split_once('/').map(|(_, short)| short);
        !here.iter().any(|b| Some(b.name.as_str()) == short)
    });
    here.append(&mut remote);
    Ok(here)
}

/// Does what the user asked for. `trash` takes new files that are discarded.
pub fn act(
    top: &Path,
    action: &Action,
    trash: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let on_files = |args: &[&str], entries: &[&FileChange]| {
        if entries.is_empty() {
            return Ok(());
        }
        // Thousands of names do not fit on a command line.
        let names: Vec<&str> = entries.iter().flat_map(|entry| entry.paths()).collect();
        let mut command = git(top);
        command
            .args(args)
            .args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        run(command, Some(&names.join("\0"))).map(|_| ())
    };
    match action {
        Action::Stage(entries) => on_files(&["add", "--all"], &entries.iter().collect::<Vec<_>>()),
        Action::Unstage(entries) => {
            on_files(&["reset", "--quiet"], &entries.iter().collect::<Vec<_>>())
        }
        Action::Discard(entries) => {
            let (new, known): (Vec<&FileChange>, Vec<&FileChange>) =
                entries.iter().partition(|entry| entry.kind == Kind::New);
            on_files(&["restore", "--worktree"], &known)?;
            for entry in new {
                trash(&top.join(&entry.path))
                    .map_err(|error| format!("{} is still there: {error}", entry.path))?;
            }
            Ok(())
        }
        Action::Commit(message) => {
            let mut command = git(top);
            command.args(["commit", "--quiet", "--file=-"]);
            run(command, Some(message)).map(|_| ())
        }
        Action::Switch(branch) => {
            let mut command = git(top);
            command.args(["switch", "--quiet"]);
            if branch.remote {
                command.arg("--track");
            }
            command.arg(OsStr::new(&branch.name));
            run(command, None).map(|_| ())
        }
    }
}

/// Reports the state of the repository from another thread, whenever it changes.
pub struct GitWatch {
    nudge: Sender<()>,
}

impl GitWatch {
    pub fn new(folder: PathBuf, report: impl Fn(Option<Status>) + Send + 'static) -> Self {
        let (nudge, nudges) = channel();
        std::thread::spawn(move || {
            let mut last = None;
            loop {
                let started = Instant::now();
                let now = status(&folder);
                // A huge repository must not keep the computer busy.
                let pause = EVERY.max(started.elapsed() * 10);
                if last.as_ref() != Some(&now) {
                    report(now.clone());
                    last = Some(now);
                }
                match nudges.recv_timeout(pause) {
                    Err(RecvTimeoutError::Disconnected) => return,
                    // Several at once need only one look.
                    _ => while nudges.try_recv().is_ok() {},
                }
            }
        });
        Self { nudge }
    }

    /// Looks again right away.
    pub fn look(&self) {
        let _ = self.nudge.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with one commit that has `old.txt`, `gone.txt` and `same.txt`.
    pub fn repository() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce(dir.path());
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["config", "commit.gpgsign", "false"],
            &["config", "core.autocrlf", "false"],
        ] {
            git_in(&root, args);
        }
        for name in ["old.txt", "gone.txt", "same.txt"] {
            fs::write(root.join(name), format!("one\ntwo\nthree\n{name}\n")).unwrap();
        }
        git_in(&root, &["add", "."]);
        git_in(&root, &["commit", "--quiet", "-m", "first"]);
        (dir, root)
    }

    fn dunce(path: &Path) -> PathBuf {
        PathBuf::from(
            fs::canonicalize(path)
                .unwrap()
                .to_string_lossy()
                .trim_start_matches(r"\\?\"),
        )
    }

    pub fn git_in(root: &Path, args: &[&str]) -> String {
        let mut command = git(root);
        command.args(args);
        String::from_utf8(run(command, None).unwrap()).unwrap()
    }

    fn list(entries: &[FileChange]) -> Vec<(&str, Kind)> {
        entries.iter().map(|e| (e.path.as_str(), e.kind)).collect()
    }

    fn do_it(top: &Path, action: Action) -> Result<(), String> {
        act(top, &action, |path| {
            fs::remove_file(path).map_err(|err| err.to_string())
        })
    }

    #[test]
    fn every_kind_of_change_is_listed_staged_and_committed() {
        let (_dir, root) = repository();
        git_in(&root, &["mv", "old.txt", "new name.txt"]);
        fs::remove_file(root.join("gone.txt")).unwrap();
        fs::write(root.join("same.txt"), "one\n2\nthree\nsame.txt\n").unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub/é [x].bin"), [0, 1, 2]).unwrap();

        // From a folder inside the repository, everything is still there.
        let before = status(&root.join("sub")).unwrap();
        assert_eq!(before.branch, "main");
        assert_eq!(list(&before.staged), [("new name.txt", Kind::Renamed)]);
        assert_eq!(before.staged[0].from.as_deref(), Some("old.txt"));
        let unstaged = [
            ("gone.txt", Kind::Deleted),
            ("same.txt", Kind::Modified),
            ("sub/é [x].bin", Kind::New),
        ];
        assert_eq!(list(&before.unstaged), unstaged);

        do_it(&before.top, Action::Unstage(before.staged.clone())).unwrap();
        assert!(status(&root).unwrap().staged.is_empty());
        let all = status(&root).unwrap().unstaged;
        do_it(&before.top, Action::Stage(all)).unwrap();
        let staged = status(&root).unwrap();
        assert!(staged.unstaged.is_empty());
        assert_eq!(staged.staged.len(), 4);
        do_it(&before.top, Action::Commit("Second\n\n# kept?".into())).unwrap();
        let after = status(&root).unwrap();
        assert!(after.staged.is_empty() && after.unstaged.is_empty());
        assert!(git_in(&root, &["log", "-1", "--format=%s"]).starts_with("Second"));
    }

    #[test]
    fn a_diff_has_the_lines_and_numbers_of_git() {
        let (_dir, root) = repository();
        fs::write(root.join("same.txt"), "one\n2\nthree\n--- x\nsame.txt").unwrap();
        fs::write(root.join("bytes"), [0, 1, 2]).unwrap();
        fs::write(root.join("new.txt"), "a\nb\n").unwrap();
        git_in(&root, &["mv", "old.txt", "moved.txt"]);
        let status = status(&root).unwrap();
        let diff = |path: &str| {
            let mut all = status.staged.iter().chain(&status.unstaged);
            let entry = all.find(|e| e.path == path).unwrap();
            let lines = diff(&root, entry).unwrap().into_iter();
            let lines = lines.map(|line| (line.kind, line.old, line.new, line.text));
            lines.collect::<Vec<_>>()
        };
        use LineKind::{Added, Note, Removed, Same};
        let line = |kind, old, new, text: &str| (kind, old, new, text.to_string());
        assert_eq!(
            diff("same.txt"),
            [
                line(Note, None, None, "@@ -1,4 +1,5 @@"),
                line(Same, Some(1), Some(1), "one"),
                line(Removed, Some(2), None, "two"),
                line(Added, None, Some(2), "2"),
                line(Same, Some(3), Some(3), "three"),
                line(Removed, Some(4), None, "same.txt"),
                line(Added, None, Some(4), "--- x"),
                line(Added, None, Some(5), "same.txt"),
                line(Note, None, None, "No newline at the end of the file"),
            ]
        );
        let new = diff("new.txt");
        assert_eq!(new.last().unwrap(), &line(Added, None, Some(2), "b"));
        assert!(diff("bytes").iter().any(|l| l.3.contains("binary file")));
        assert!(diff("moved.txt")
            .iter()
            .any(|l| l.3 == "rename from old.txt"));
    }

    #[test]
    fn discarding_leaves_everything_else_alone() {
        let (_dir, root) = repository();
        for name in ["old.txt", "same.txt", "new.txt", "other.txt"] {
            fs::write(root.join(name), "changed\n").unwrap();
        }
        git_in(&root, &["add", "old.txt"]);
        fs::write(root.join("old.txt"), "changed twice\n").unwrap();
        let mut entries = status(&root).unwrap().unstaged;
        entries.retain(|entry| entry.path != "same.txt" && entry.path != "other.txt");
        do_it(&root, Action::Discard(entries)).unwrap();
        let read = |name: &str| fs::read_to_string(root.join(name)).ok();
        // What is staged is what it goes back to.
        assert_eq!(read("old.txt").as_deref(), Some("changed\n"));
        assert_eq!(read("same.txt").as_deref(), Some("changed\n"));
        assert_eq!(read("other.txt").as_deref(), Some("changed\n"));
        assert_eq!(read("new.txt"), None);
    }

    #[test]
    fn branches_are_listed_and_switched() {
        let (_dir, root) = repository();
        git_in(&root, &["branch", "work"]);
        git_in(&root, &["update-ref", "refs/remotes/origin/work", "HEAD"]);
        git_in(&root, &["update-ref", "refs/remotes/origin/far", "HEAD"]);
        let mut names: Vec<_> = branches(&root)
            .unwrap()
            .into_iter()
            .map(|branch| (branch.name, branch.remote))
            .collect();
        names.sort();
        let expected = [("main", false), ("origin/far", true), ("work", false)];
        assert_eq!(names, expected.map(|(name, far)| (name.to_string(), far)));
        let switch = |name: &str| {
            let (name, remote) = (name.to_string(), false);
            do_it(&root, Action::Switch(Branch { name, remote }))
        };
        switch("work").unwrap();
        assert_eq!(status(&root).unwrap().branch, "work");
        assert!(switch("nowhere").unwrap_err().contains("nowhere"));
    }

    #[test]
    fn a_repository_without_a_commit_works() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(status(dir.path()), None);
        git_in(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
        fs::write(dir.path().join("a.txt"), "a\n").unwrap();
        let before = status(dir.path()).unwrap();
        assert_eq!(before.branch, "main");
        do_it(&before.top, Action::Stage(before.unstaged.clone())).unwrap();
        let staged = status(dir.path()).unwrap();
        assert_eq!(list(&staged.staged), [("a.txt", Kind::Added)]);
        do_it(&before.top, Action::Unstage(staged.staged)).unwrap();
        assert_eq!(status(dir.path()).unwrap().unstaged, before.unstaged);
    }
}
