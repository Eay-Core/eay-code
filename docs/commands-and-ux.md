# Interface, Commands & Headless Mode

Sections 1 to 4 describe the terminal app and headless mode, which work today.

---

## Starting eay-code

| Command | Opens |
| :--- | :--- |
| `eay-code [folder]` | Desktop window |
| `eay-code --tui [folder]` | Terminal app |
| `eay-code -p "..." [folder]` | Headless mode |
| `... \| eay-code` | Headless mode, with the piped text as the prompt |

- Without a folder, the current one is used.
- A folder given without `-p` or `--tui` opens the window, even when input is piped.
- Without a display, `eay-code` prints a message that points to `--tui` and exits with code 1.
- A build without the desktop app (`--no-default-features`) opens the terminal app instead of the window.
- `--model`, `--resume` and the other chat options have no effect on the desktop window yet.

---

## Desktop window

| Area | Now | Planned |
| :--- | :--- | :--- |
| Left | File tree, or the changes in git | |
| Middle | Tabs to edit files, and the diff of a changed file | |
| Right | Claude Code, Codex and EAY in tabs | EAY in the window itself ([#10](https://github.com/Eay-Core/eay-code/issues/10)) |
| Bottom | Terminals in tabs | |

It does not need eay-core. On macOS, use `Cmd` in place of `Ctrl`.

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+P` | Go to file |
| `Ctrl+Shift+P` | All commands, including those without a shortcut |
| `Ctrl+O` / `Ctrl+Shift+O` | Open a folder / a recent folder, in a new window |
| `Ctrl+N` / `Ctrl+Shift+N` | New file / folder, in the selected folder |
| `Ctrl+R` | Refresh files |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / save all |
| `Ctrl+F` / `Ctrl+H` (`Cmd+Shift+H` on macOS) | Find / replace in the open file |
| `F3` / `Shift+F3` | Next / previous match |
| `Ctrl+Shift+F` | Search in all files of the folder |
| `Ctrl+W` | Close tab |
| `Ctrl+1` to `Ctrl+9` | Go to that tab |
| `Ctrl+Shift+E` / `Ctrl+E` | Move the keyboard to the file tree / the open file |
| `Ctrl+Shift+G` | Move the keyboard to the changes in git |
| `Ctrl+Shift+J` / `Ctrl+Shift+A` | Move the keyboard to the terminal / the agent, and start one if there is none |
| `Ctrl+Shift+T` | New terminal |
| `Ctrl+Shift+L` | Type the selected code, or the path of the open or selected file, into the agent |
| `Ctrl+B` / `Ctrl+Shift+B` / `Ctrl+J` | Show or hide files / agents / terminal |

In the file tree, the arrow keys move and open folders, `Enter` opens a file, `F2` renames, and `Delete` moves to the system trash after a question. A right click lists these actions.

### Editor

- A dot marks a tab with unsaved edits. Closing the tab asks first. Closing the window does not ask: the edits are back the next time you open the folder.
- When a file changes on disk, its tab follows. If you have unsaved edits, you choose which version to keep.
- Saving keeps the line endings, the encoding (UTF-8 or UTF-16) and the final newline.
- Bash, C, C++, CSS, Dart, Go, HTML, Java, JavaScript, JSON, Markdown, PHP, Python, Rust, TOML, TypeScript and YAML have colours.
- Files over 10 MB are read-only, and only the first 50 MB are shown. Binary files show their bytes, read-only.
- The search in the folder skips files that git ignores, files over 2 MB and files that are not UTF-8. It shows up to 500 places.

### Git

- **Changes** next to the file tree lists what is staged and what is not. It follows what agents and other programs do.
- A click, or the arrow keys, show the diff. `Space` stages or unstages the file, `Enter` opens it, and `Delete` discards its changes. `PageUp` and `PageDown` scroll the diff.
- Discarding asks first and names the files. A new file goes to the trash. Other changes that are not staged are lost.
- The branch is in the status bar. A click there switches it.
- eay-code runs your own `git`, with your settings, hooks and signing. It commits only when you press **Commit**, and never pushes.

### Terminals

A terminal starts PowerShell on Windows and your own shell elsewhere, in the open folder.

- While a terminal or agent has the keyboard, `Ctrl` with a letter goes to the program. Shortcuts with `Ctrl+Shift`, and `Ctrl+1` to `Ctrl+9`, still work. On macOS, `Cmd` is for eay-code and `Ctrl` for the program.
- Drag to select, double-click for a word, three clicks for a line. `Ctrl+C` copies the selection, or stops the program when nothing is selected. `Ctrl+V` pastes.
- `Shift+PageUp`, `Shift+PageDown` and the wheel scroll back. A click opens a link.
- The tab closes when its program ends well, or when you leave a shell. After an error it stays, so you can read the message. Closing a tab or the app ends everything that runs in it.
- Input methods (IME), for example for Japanese, do not work in terminals or the editor yet: eayui offers them to its own text fields only.

### Agents

eay-code starts the Claude Code or Codex that is installed on your computer, unchanged, in a terminal. You sign in there, and it uses your own settings, skills and MCP servers. eay-code does not read or change any of them. EAY starts the terminal app of eay-code, which needs a running eay-core.

- **Resume** uses the agent's own list of earlier sessions.
- `Ctrl+Shift+A` starts the default agent. Choose it with the `Default agent` commands in `Ctrl+Shift+P`.
- `Shift+Enter` starts a new line in the prompt.
- Files that an agent changes are reloaded in the tree and in open tabs.

### Files

- The tree follows changes on disk. Files that git ignores are dimmed, and `Ctrl+P` leaves them out.
- Theme, recent folders, and for each folder the window size, panels, tabs and open folders are remembered in `eay-code/desktop.json` in the local data folder (`%LOCALAPPDATA%`, `~/.local/share` or `~/Library/Application Support`).

---

## 1. Interactive TUI Layout

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ eay-code v0.1 · project: my-app (main) · agent/builder · gw v0.7 ● ok   │
├─────────────────────────────────────────────────────────────────────────┤
│                                                                         │
│  you › refactor the login form validation and run tests                 │
│                                                                         │
│  agent/builder · anthropic/claude-sonnet · 6.4s · 1.8K tok              │
│  ┌─ Activity (4 steps · 3 tools) ────────────────────────────────────┐  │
│  │ ✓ read_file   src/components/LoginForm.tsx                  12ms  │  │
│  │ ✓ edit_file   src/components/LoginForm.tsx (+18/-6)         19ms  │  │
│  │ ▸ run_command npm test                                     1.4s…  │  │
│  └───────────────────────────────────────────────────────────────────┘  │
│                                                                         │
│  Updated `LoginForm.tsx` to validate email format before submit and     │
│  verified all 14 unit tests pass.                                       │
│                                                                         │
├─────────────────────────────────────────────────────────────────────────┤
│ › Ask eay-code to inspect, edit, or run commands…  (/ for commands)     │
│   Model: agent/builder  Skills: +concise  Approval: manual_for_writes   │
└─────────────────────────────────────────────────────────────────────────┘
```

### Interactive Tool Approval Overlay
When an agent's `tool_policy.approval` is `manual_for_writes` or `manual` (for example before running `write_file`, `edit_file`, `delete_file`, or `run_command`), `eay-code` opens a compact non-blocking modal:
- Shows tool name, exact target file or shell command, and a **live `expires_at` countdown** (`58s`).
- Press **`y` / `Enter`** to Approve, **`n` / `Esc`** to Deny.

---

## 2. Slash Commands

| Command | Action |
| :--- | :--- |
| `/model [id]` | Open fuzzy picker to switch model or combo (`auto`, `auto/coding`, `claude-sonnet`, `ollama/...`) |
| `/agent [name]` | Switch to a saved `eay-gateway` agent profile (`agent/builder`, `agent/reviewer`, …) |
| `/team [name]` | Bind a saved team roster (`x-eay-team`) for multi-agent delegation |
| `/skill [name]` | Toggle `x-eay-skills` loadouts (including skills installed from `skills.sh`) |
| `/session` | Browse, resume, or rename saved gateway sessions (shared with `eay-workspace`) |
| `/project` | Inspect or bind the current folder as an `eay-gateway` project |
| `/diff` | Display colorized `git diff` of uncommitted changes in the current project |
| `/status` | Show gateway health, connected providers, active session tokens & estimated cost |
| `/clear` | Start a fresh session in the current project |
| `/quit` | Cleanly exit and restore terminal |

---

## 3. Keybindings

| Shortcut | Action |
| :--- | :--- |
| `Enter` | Send prompt (`Shift+Enter` or `Alt+Enter` inserts newline) |
| `Esc` | Cancel active stream / close open modal |
| `Ctrl+M` | Quick model / agent switcher |
| `Ctrl+K` | Command palette / slash command menu |
| `Ctrl+O` | Toggle expanded tool call output & reasoning blocks |
| `PageUp` / `PageDown` | Scroll transcript history |
| `Ctrl+C` | Abort active run (press twice to exit) |

---

## 4. Headless / Scripting Mode (CI & Automation)

Run `eay-code` non-interactively in shell pipelines, git hooks, or CI jobs:

```sh
# Pipe a diff into eay-code for automated review
git diff main | eay-code -p "Review this diff for bugs and security issues" --model agent/reviewer

# Structured JSON output for downstream scripts
eay-code -p "Summarize failing tests" --json --no-failover

# Auto-approve tool calls in trusted local automation
eay-code -p "Run cargo fmt and fix clippy warnings" --model agent/builder --yes
```

Exit codes:
- `0` — Completed successfully
- `1` — Gateway unreachable, model error, or tool failure
- `2` — Invalid CLI flags, empty prompt, or a folder that does not exist
