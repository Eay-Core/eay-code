# Architecture, Stack & Coding Conventions

`eay-code` is a terminal app today and is becoming a desktop IDE. This page starts with the planned structure; sections 1 to 5 describe the code as it is now.

---

## Planned: desktop IDE

> Not built yet. Tracked in [#2](https://github.com/Eay-Core/eay-code/issues/2).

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

## 1. Tech Stack (terminal app)

- **Language & Runtime**: Rust (2021 edition, MSRV 1.80+) · `tokio` (async runtime)
- **TUI & Terminal**: `ratatui` + `crossterm` (alternate screen, mouse scroll, 60fps reactive rendering)
- **CLI & Config**: `clap` (derive) · `serde` / `serde_json` · `toml` (`~/.config/eay-code/config.toml`)
- **Networking**: `reqwest` (rustls, streaming SSE) · `eventsource-stream` / custom line SSE parser
- **Syntax & Diff Rendering**: `syntect` (or lightweight token highlighter) · `similar` (unified inline diffs)
- **Testing & Quality**: `cargo fmt --check` · `cargo clippy -- -D warnings` · `cargo test`

---

## 2. Crate & Module Layout

```text
eay-code/
├── Cargo.toml
├── rustfmt.toml
├── clippy.toml
├── src/
│   ├── main.rs                 CLI entrypoint (clap), config bootstrap, TUI vs headless dispatch
│   ├── config.rs               Config loader (~/.config/eay-code/config.toml + env overrides)
│   ├── gateway/                ONLY module allowed to make HTTP/SSE calls
│   │   ├── mod.rs              GatewayClient (base_url, admin_token, virtual_key, headers)
│   │   ├── chat.rs             Streaming /v1/chat/completions SSE reader + reasoning/usage parser
│   │   ├── events.rs           /gateway/events SSE subscriber with exponential-backoff reconnect
│   │   ├── projects.rs         Auto-resolve or register cwd as a gateway project (`prj_…`)
│   │   ├── resources.rs        Models, agents, teams, skills, sessions, approvals API calls
│   │   └── types.rs            Typed Rust structs matching eay-gateway v0.7+ JSON payloads
│   ├── app/
│   │   ├── state.rs            Pure AppState (messages, active model/agent/skills, pending approvals, scroll)
│   │   ├── actions.rs          Action enum (SendPrompt, CancelRun, SwitchModel, AnswerApproval, …)
│   │   ├── commands.rs         Slash-command parser & autocomplete (/model, /agent, /skill, /diff, …)
│   │   └── headless.rs         Non-interactive runner (`eay-code -p "..."`) for scripts & CI
│   ├── ui/
│   │   ├── mod.rs              Root layout (Header bar, Transcript pane, Activity strip, Composer, Modals)
│   │   ├── markdown.rs         Terminal markdown renderer (headings, lists, tables, code blocks)
│   │   ├── tool_card.rs        Live tool execution cards (read_file, edit_file, run_command, delegate)
│   │   ├── diff_view.rs        Colorized unified diff widget for file edits
│   │   ├── approval_modal.rs   Interactive [A]pprove / [D]eny overlay with live expires_at countdown
│   │   └── picker_modal.rs     Fuzzy picker overlay for /model, /agent, /team, /skill, /session
│   └── tests/                  Integration tests with mock HTTP/SSE gateway server
└── docs/
```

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

1. **Single Network Boundary**: All `reqwest` HTTP/SSE calls live strictly in `src/gateway/`. UI and state modules never touch HTTP or raw JSON directly.
2. **Zero Panics in the TUI**: Never call `.unwrap()` or `.expect()` in `src/ui/` or the main event loop. Always restore the terminal (`disable_raw_mode`, `LeaveAlternateScreen`) via a RAII drop guard even on error or panic.
3. **Pure State Transitions**: Keep `AppState` transitions in `src/app/state.rs` deterministic and unit-testable without spawning a terminal.
4. **Module Size**: Keep source files focused (< ~400 lines). Split large UI widgets into `src/ui/*`.
5. **Cross-Platform Terminal Safety**: Use `crossterm` exclusively (macOS, Linux, Windows). Never hardcode raw ANSI escape sequences outside `ratatui::style`.
6. **Zero Warnings Policy**: Every commit must pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
