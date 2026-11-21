# eay-code

**Multi-Provider Terminal Coding Agent (CLI & TUI)** powered by [`eay-gateway`](https://github.com/nannndev/eay-gateway).

Code, refactor, run builds/tests, inspect git diffs, approve tool calls, and orchestrate specialist agents directly from your terminal — using **any model, OAuth subscription, API key, agent, team, skill, or MCP server** routed by your local `eay-gateway`.

---

## Why `eay-code`?

Most terminal coding agents lock you into a single AI vendor. `eay-code` talks to your local **`eay-gateway`** daemon, giving you:

- **Switch models mid-session**: Jump from `anthropic/claude-sonnet` to `openai/gpt-5`, `gemini-2.5-pro`, `ollama/qwen2.5-coder`, `auto/coding`, or `agent/builder` without losing conversation memory.
- **Synced with `eay-workspace`**: Projects, sessions (`x-eay-session-id`), saved agents, team rosters, skills (`skills.sh`), and MCP servers live in `eay-gateway`, so you can start a task in the terminal and inspect it in the browser (or vice versa).
- **Safe Built-In Project Tools**: Uses `eay-gateway`'s confined 10-tool `eay_project` runtime (`read_file`, `write_file`, `edit_file`, `find_files`, `grep`, `git_status`, `move_file`, `delete_file`, `run_command`) with interactive terminal approval prompts.
- **Native Single Binary**: Built in **Rust** (`ratatui` + `tokio` + `clap`) — instant `<15ms` startup, ~10 MB footprint, zero Node/Python runtime needed.

---

## Architecture Overview

```text
┌───────────────────────────────────────────────────────────┐
│                      eay-code (TUI/CLI)                   │
│  Streaming Markdown · Tool Cards · Diffs · Approval Modal │
└────────────────────────────┬──────────────────────────────┘
                             │ HTTP + SSE (/v1/chat/completions, /gateway/events)
                             ▼
┌───────────────────────────────────────────────────────────┐
│                     eay-gateway (v0.7+)                   │
│  Multi-Provider Router · Agents & Teams · Skills · MCP    │
│  eay_project (10 file/git/shell tools) · Approvals · DB   │
└────────────────────────────┬──────────────────────────────┘
                             │
         ┌───────────────────┼───────────────────┐
         ▼                   ▼                   ▼
   Claude / OpenAI     Gemini / NVIDIA     Ollama / Local
```

---

## Planned CLI Usage

```sh
# Launch interactive TUI in the current directory (auto-binds/creates project)
eay-code

# Start with a specific model, agent, or skill loadout
eay-code --model agent/builder --skills frontend-design,concise

# Headless one-shot mode (ideal for scripts, git hooks, and CI)
eay-code -p "Fix all TypeScript lint errors and verify with npm run build" --yes

# Resume a previous session (shared with eay-workspace)
eay-code --resume
```

---

## Documentation

- [Architecture, Stack & Coding Conventions](docs/architecture.md) — Rust crate layout, `ratatui` event loop, gateway API contract, and strict coding rules.
- [TUI UX, Slash Commands & Headless Mode](docs/commands-and-ux.md) — Interactive terminal layout, keybindings, `/model`, `/agent`, `/skill`, `/approve`, and CI scripting mode.
- [Implementation Roadmap](docs/roadmap.md) — Phased delivery plan from Phase 1 Core TUI to Homebrew/GitHub Releases.

## Part of the `eay` Ecosystem

- **`eay-gateway`** — High-performance Rust multi-provider AI gateway, router, MCP host, and agent runtime.
- **`eay-workspace`** — Browser-based agentic IDE & control plane with Canvas, file explorer, skills marketplace, and live Agent Tree.
- **`eay-code`** — Native terminal coding agent (this repo).
- **`eay-battle`** — Local multi-model & multi-agent AI Battle Arena and benchmark suite.
