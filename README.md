# eay-code

**A native coding IDE with the original Claude Code and Codex built in**, made in Rust with [eayui](https://github.com/Eay-Core/eayui). Other models are available through [eay-core](https://github.com/Eay-Core/eay-core).

> **Status:** the desktop app has a file tree, terminals, and Claude Code and Codex side by side. It shows files but cannot edit them yet. The terminal app (`--tui`) and the headless mode work today and need a running eay-core. See the [roadmap](docs/roadmap.md).

## Where it is going

```text
┌ Files ──┬ Editor / Diff ──────┬ Agent ────────┐
│ src/    │ main.rs             │ [Claude Code] │
│  app.rs │                     │ [Codex]       │
│  ui.rs  │                     │ [EAY]         │
├─────────┴─────────────────────┴───────────────┤
│ Terminal                                      │
└───────────────────────────────────────────────┘
```

- **Original agents by default.** Claude Code and Codex run as the programs you installed, with your own login, settings, skills and MCP servers. `eay-code` does not read their credentials or change their traffic.
- **Any other model through eay-core.** The EAY tab uses your connected providers, agents, teams and skills, and shares sessions with `eay-workspace`.
- **Works without eay-core.** Only the EAY tab needs it.
- **Two modes.** A desktop window, and the terminal app for servers and SSH.

### How it differs from eay-workspace

| | eay-workspace | eay-code (planned) |
|---|---|---|
| Built with | React and Tauri | Rust and eayui |
| Default agent | Any model through eay-core | The original Claude Code and Codex |
| Needs eay-core | Yes | Only for the EAY tab |
| Terminal mode | No | Yes |

## Use it today

You need Rust 1.92 or newer. The terminal app and headless mode also need a running [eay-core](https://github.com/Eay-Core/eay-core).

```sh
cargo install --path .

# Desktop app, in the current or another folder
eay-code
eay-code path/to/folder

# Terminal app
eay-code --tui

# Start with an agent and skills
eay-code --tui --model agent/builder --skills frontend-design,concise

# One prompt without the interface, for scripts and CI
eay-code -p "Fix all TypeScript lint errors and verify with npm run build" --yes
```

For servers and CI, leave out the desktop app. This build needs no GPU libraries, and `eay-code` opens the terminal app:

```sh
cargo install --path . --no-default-features
```

### Work on the desktop app

`cargo dev` opens the app, and rebuilds and reopens it each time the code changes. Tabs, panels and theme come back as they were. A build that fails leaves the open app alone.

```sh
cargo dev path/to/folder
```

## Documentation

- [Architecture](docs/architecture.md)
- [Interface, commands and headless mode](docs/commands-and-ux.md)
- [Roadmap](docs/roadmap.md)

## Part of the EAY ecosystem

- **[eay-core](https://github.com/Eay-Core/eay-core)**: local gateway for providers, agents, skills and MCP
- **eay-workspace**: agent workspace for desktop and browser
- **eay-code**: this repo
- **eay-battle**: compares models and agents side by side
- **[eayui](https://github.com/Eay-Core/eayui)**: the UI framework
