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

## Planned: desktop window

> The window opens but is still empty. See [#4](https://github.com/Eay-Core/eay-code/issues/4).

| Area | Content |
| :--- | :--- |
| Left | File tree and list of changed files |
| Middle | Editor tabs and diffs |
| Right | Agent tabs: Claude Code, Codex, EAY |
| Bottom | Terminal tabs |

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
