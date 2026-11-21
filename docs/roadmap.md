# Implementation Roadmap

## Phase 1 — Core CLI & Streaming TUI (MVP)
- [ ] Scaffold Rust project (`Cargo.toml`, `clap`, `tokio`, `reqwest`, `ratatui`, `crossterm`, `rustfmt.toml`, `clippy.toml`).
- [ ] Implement `src/gateway/` client (`GET /health`, `GET /gateway/models`, `GET /gateway/agents`, `GET /gateway/skills`, streaming `POST /v1/chat/completions` with `x-eay-source: eay-code`).
- [ ] Config file support (`~/.config/eay-code/config.toml`) + CLI flags (`--gateway`, `--model`, `--skills`, `--token`, `--key`).
- [ ] Interactive `ratatui` TUI:
  - Header status bar (gateway health, project, active model/agent, token counter).
  - Scrollable transcript with terminal Markdown rendering (headings, lists, fenced code blocks).
  - Multi-line composer with slash command menu (`/model`, `/agent`, `/skill`, `/clear`, `/status`, `/quit`).
- [ ] Headless one-shot mode (`eay-code -p "..."`, stdin piping, `--json`).

## Phase 2 — Project Sync, Live Tools & Approvals
- [ ] Auto-detect `cwd` against `GET /gateway/projects` (or prompt to register folder) so all 10 built-in `eay_project` tools (`read_file`, `edit_file`, `run_command`, `git_status`, etc.) work out of the box.
- [ ] Subscribe to `GET /gateway/events` SSE for real-time phase & tool call cards (`read_file`, `edit_file`, `run_command`, `eay_delegate`).
- [ ] Interactive **Approval Modal** (`GET/POST /gateway/approvals/:id`) with live `expires_at` countdown (`[Y] Approve` / `[N] Deny`).
- [ ] Session persistence & `/session` fuzzy picker synced seamlessly with `eay-workspace`.
- [ ] `/diff` viewer widget for colorized unified git diffs.

## Phase 3 — Multi-Agent Teams, Polish & Distribution
- [ ] `/team` roster binding & live subagent tree strip inside the TUI.
- [ ] `@file` mention autocomplete in the composer (fuzzy file search inside project root).
- [ ] Syntax highlighting for code blocks & copy-to-clipboard shortcut.
- [ ] GitHub Actions CI (`fmt`, `clippy`, `test`, static Linux musl + macOS Universal + Windows binaries) and Homebrew formula (`brew install nannndev/tap/eay-code`).
