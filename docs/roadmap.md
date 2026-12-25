# Roadmap

`eay-code` is becoming a desktop IDE built with [eayui](https://github.com/Eay-Core/eayui), with the original Claude Code and Codex as its default agents. The terminal app stays as a second mode. The overview is in [#2](https://github.com/Eay-Core/eay-code/issues/2).

## Done: terminal app

- [x] Gateway client: health, models, agents, skills, projects, sessions and streamed chat
- [x] Config file and command line flags
- [x] Terminal interface with Markdown, slash commands and pickers
- [x] Headless mode (`eay-code -p "..."`, piped input, `--json`)
- [x] The current folder is matched to an eay-core project
- [x] Live tool steps, approvals and `/diff`
- [x] Sessions shared with `eay-workspace`

## Stage 1: usable IDE

- [x] Shared core with separate desktop and terminal apps ([#3](https://github.com/Eay-Core/eay-code/issues/3))
- [x] Main window with file tree, tabs and panels ([#4](https://github.com/Eay-Core/eay-code/issues/4))
- [x] Built-in terminal that runs a real shell, still without input methods (IME) ([#7](https://github.com/Eay-Core/eay-code/issues/7))
- [x] The original Claude Code and Codex as default agents ([#8](https://github.com/Eay-Core/eay-code/issues/8))
- [x] Edit, save and search files ([#5](https://github.com/Eay-Core/eay-code/issues/5))
- [x] Review and commit changes ([#6](https://github.com/Eay-Core/eay-code/issues/6))

## Stage 2: chat panels

- [ ] Codex ([#9](https://github.com/Eay-Core/eay-code/issues/9))
- [ ] EAY, for any model through eay-core ([#10](https://github.com/Eay-Core/eay-code/issues/10))
- [ ] Decide whether and how Claude Code gets one ([#11](https://github.com/Eay-Core/eay-code/issues/11))

## Stage 3: usage and release

- [ ] Token usage of native sessions ([#12](https://github.com/Eay-Core/eay-code/issues/12))
- [ ] Installers, signed releases and updates ([#13](https://github.com/Eay-Core/eay-code/issues/13))

## Later, for the terminal app

- [ ] `/team` with a live view of the subagents
- [ ] `@file` completion in the message box
- [ ] Syntax colours in code blocks, and a shortcut to copy them

## Not planned for now

- Language servers, a debugger and an extension system
- Changing or intercepting the traffic of Claude Code or Codex
