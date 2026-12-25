# Architecture, Stack & Coding Conventions

`eay-code` is a terminal app that is becoming a desktop IDE. This page starts with the planned structure; sections 1 to 5 describe the code as it is now.

---

## Planned: desktop IDE

> The shared core and the main window exist. The rest is tracked in [#2](https://github.com/Eay-Core/eay-code/issues/2).

```text
              ┌──────────────── shared core ────────────────┐
              │ gateway client · config · sessions · folder │
              └──────┬──────────────────────────────┬───────┘
            desktop app (eayui)              terminal app (ratatui)
                     │
     ┌───────────────┼──────────────────────┐
     ▼               ▼                      ▼
 Claude Code       Codex                   EAY
 original CLI      original CLI            eay-core
 in the built-in   in the built-in         HTTP + SSE
 terminal          terminal, later also
                   `codex app-server`
```

- **Shared core.** No dependency on `eayui`, `ratatui` or `crossterm`, so both apps use the same code ([#3](https://github.com/Eay-Core/eay-code/issues/3)).
- **Native agents.** `eay-code` starts the unmodified CLI installed on the machine. Sign-in stays inside that CLI. `eay-code` never reads, stores or forwards its credentials, and does not change its config or traffic ([#8](https://github.com/Eay-Core/eay-code/issues/8)).
- **Terminal.** A local pseudo terminal with a real terminal emulator, which does not need eay-core ([#7](https://github.com/Eay-Core/eay-code/issues/7)).
- **EAY agent.** Everything that uses eay-core goes through the existing gateway client ([#10](https://github.com/Eay-Core/eay-code/issues/10)).
- **Open decision.** Whether Claude Code also gets a chat panel, and how it would connect ([#11](https://github.com/Eay-Core/eay-code/issues/11)).

---

## 1. Tech Stack

- **Language & Runtime**: Rust (2021 edition, MSRV 1.92+) · `tokio` (async runtime)
- **Desktop**: `eayui`, pinned to one version in `crates/desktop/Cargo.toml`
- **TUI & Terminal**: `ratatui` + `crossterm` (alternate screen, mouse scroll, 60fps reactive rendering)
- **CLI & Config**: `clap` (derive) · `serde` / `serde_json` · `toml` (`~/.config/eay-code/config.toml`)
- **Networking**: `reqwest` (rustls, streaming SSE) · `eventsource-stream` / custom line SSE parser
- **Syntax & Diff Rendering**: `syntect` (or lightweight token highlighter) · `similar` (unified inline diffs)
- **Testing & Quality**: `cargo fmt --check` · `cargo clippy -- -D warnings` · `cargo test`

---

## 2. Crate & Module Layout

```text
eay-code/
├── src/                        The `eay-code` program
│   ├── main.rs                 Reads the flags and starts one of the modes
│   ├── launch.rs               Chooses desktop, terminal or headless
│   └── headless.rs             Non-interactive runner (`eay-code -p "..."`) for scripts & CI
├── crates/
│   ├── core/                   Shared by both apps. No `eayui`, `ratatui` or `crossterm`
│   │   └── src/
│   │       ├── config.rs       Flags, config file (~/.config/eay-code/config.toml) and env
│   │       ├── session.rs      Session ids
│   │       └── gateway/        ONLY module allowed to make HTTP/SSE calls
│   │           ├── mod.rs      GatewayClient (base_url, admin_token, virtual_key, headers)
│   │           ├── chat.rs     Streaming /v1/chat/completions SSE reader + usage parser
│   │           ├── events.rs   /gateway/events SSE subscriber with reconnect
│   │           ├── projects.rs Matches a folder to a gateway project (`prj_…`), git branch and diff
│   │           ├── resources.rs Models, agents, teams, skills, sessions, approvals API calls
│   │           └── types.rs    Typed structs matching the gateway's JSON payloads
│   ├── tui/                    Terminal app
│   │   └── src/
│   │       ├── lib.rs          Terminal setup and event loop
│   │       ├── events.rs       Results of background work, applied to the state
│   │       ├── input.rs        Keyboard and mouse
│   │       ├── actions.rs      Prompts, pickers and slash commands
│   │       ├── app/            AppState and the slash-command parser
│   │       └── ui/             Layout, Markdown, tool cards, diff and modals
│   └── desktop/                Desktop app on `eayui`
│       └── src/
│           ├── app.rs          State of the window and how messages and keys change it
│           ├── view.rs         Layout and looks. Never changes state or reads the disk
│           ├── overlay.rs      Palette and dialogs
│           ├── commands.rs     Every action with its name and shortcut
│           ├── tree.rs         File tree: open folders, rows, selection
│           ├── files.rs        Lists, reads, searches, creates, renames and trashes files
│           ├── editor/         Text and undo, reading and saving, syntax colours, drawing
│           ├── drafts.rs       Keeps unsaved edits for the next start
│           ├── git.rs          Runs the user's own git and reads what it says
│           ├── changes.rs      State of the changed files and the diff, drawn by changes_view.rs
│           ├── jobs.rs         Runs slow file work on other threads
│           ├── watch.rs        Reports changes on disk
│           ├── store.rs        Remembers theme, recent folders and the state of each window
│           └── theme.rs        Colours, the same as eay-workspace
└── docs/
```

The `desktop` feature is on by default. `cargo build --no-default-features` leaves out `crates/desktop`, and with it the GPU stack.

Terminals and agents are the same thing: `terminal/` runs a program in a pseudo terminal and understands its output with `alacritty_terminal`. That happens on a thread for each terminal. The window copies what is visible once per frame, however fast the output is. eay-code draws the cells itself. This can move to eayui when another app needs it.

`editor/` draws the open file the same way: only the lines in view, split into coloured pieces. The colours come from tree-sitter, with the grammars that `eay-codemap` uses. An edit moves the old colours along at once, and the file is parsed again in the background. A file is saved only if it is still the one that was read. Otherwise the window asks which version to keep.

`git.rs` asks `git` for its state every two seconds and after each change that eay-code notices, on its own thread. In a repository where that is slow it asks less often. The diff is the one git makes, and only the lines in view are drawn. eayui's `DiffViewer` and `CodeDiff` are not used: they draw every line, and compare the files in their own way.

`agents.rs` knows where the agents are installed and which arguments start them. It has no access to their settings.

The desktop window never lists, reads or searches files on its own thread. `jobs.rs` does that in the background and wakes the window when a result is ready, and only the rows in view are drawn. A test opens a folder with 50,000 files to keep it that way.

---

## 3. Event Loop & Data Flow

`eay-code` uses an Elm/TEA-style unidirectional async loop so the terminal UI never blocks while streaming tokens or waiting on tools:

```text
  Terminal Keys (crossterm) ──┐
  Chat Stream (SSE chunks)  ──┼──▶ mpsc::UnboundedChannel<AppEvent> ──▶ AppState::update() ──▶ ratatui::draw()
  Gateway Events (/events)  ──┘
```

1. **Non-blocking I/O**: Every network call (`/v1/chat/completions`, `/gateway/events`, `/gateway/approvals/:id`) runs in its own `tokio::spawn` task and sends typed `AppEvent`s over an `mpsc` channel.
2. **Instant Cancel (`Esc` / `Ctrl+C`)**: Dropping the active chat task's `CancellationToken` aborts the HTTP stream immediately and calls `POST /gateway/subagents/:id/cancel` when a `run_id` is active.
3. **Auto Project Binding**: On startup in `/path/to/repo`, `eay-code` checks `GET /gateway/projects` for a project whose `root` matches `cwd`. If found, it binds `x-eay-project: prj_…` automatically; otherwise it offers to register the folder via `POST /gateway/projects` so the 10 built-in `eay_project` tools work immediately.

---

## 4. `eay-gateway` Endpoints & Headers Used

| Header / Endpoint | Usage in `eay-code` |
| :--- | :--- |
| `x-eay-session-id` | Syncs terminal session history with `eay-gateway` (and `eay-workspace`) |
| `x-eay-project` | Binds the current working directory (`prj_…`) for confined file, git & shell tools |
| `x-eay-team` | Enables multi-agent delegation within a saved roster (`tm_…`) |
| `x-eay-skills` | Injects active skill presets (`+skill`) on every turn |
| `x-eay-run-id` | Correlates foreground turns with `/gateway/events` live phases & tool calls |
| `x-eay-source: eay-code` | Tags terminal usage rows separately in gateway analytics |
| `POST /v1/chat/completions` | Primary streaming inference loop |
| `GET /gateway/events` | Real-time phase, tool call, subagent & approval notifications |
| `GET/POST /gateway/approvals/:id` | Interactive terminal tool approval (`manual_for_writes` / `manual`) |
| `GET /gateway/models`, `/agents`, `/teams`, `/skills`, `/sessions` | Fuzzy pickers & session resume |

---

## 5. Strict Coding Conventions

1. **Single Network Boundary**: All `reqwest` HTTP/SSE calls live strictly in `crates/core/src/gateway/`. UI and state modules never touch HTTP or raw JSON directly.
2. **Zero Panics in the TUI**: Never call `.unwrap()` or `.expect()` in `crates/tui/src/ui/` or the main event loop. Always restore the terminal (`disable_raw_mode`, `LeaveAlternateScreen`) via a RAII drop guard even on error or panic.
3. **Pure State Transitions**: Keep `AppState` transitions in `crates/tui/src/app/state.rs` deterministic and unit-testable without spawning a terminal.
4. **Module Size**: Keep source files focused (< ~400 lines). Split large UI widgets into `crates/tui/src/ui/*`.
5. **Cross-Platform Terminal Safety**: Use `crossterm` exclusively (macOS, Linux, Windows). Never hardcode raw ANSI escape sequences outside `ratatui::style`.
6. **Zero Warnings Policy**: Every commit must pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
