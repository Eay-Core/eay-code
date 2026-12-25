//! What the user can do: send a prompt, cancel it, pick from a list, run a slash command.

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use eay_code_core::config::RuntimeConfig;
use eay_code_core::gateway::projects::capture_git_diff;
use eay_code_core::gateway::types::ChatRequestHeaders;
use eay_code_core::gateway::GatewayClient;

use crate::app::commands::{parse_slash_command, SlashCommand, COMMAND_SPECS};
use crate::app::state::{
    ActiveModal, AppState, DiffModalState, PickerEntry, PickerKind, PickerState,
};
use crate::events::{spawn_load_session, AppEvent};

pub(crate) fn apply_picker_selection(
    kind: PickerKind,
    entry: PickerEntry,
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match kind {
        PickerKind::Model => {
            state.model = entry.id.clone();
            state.status_notice = Some(format!("Switched model to {}", entry.id));
        }
        PickerKind::Agent => {
            state.model = format!("agent/{}", entry.id);
            state.status_notice = Some(format!("Switched to agent/{}", entry.id));
        }
        PickerKind::Team => {
            if entry.id == "__none__" {
                state.team_id = None;
                state.status_notice = Some("Cleared active team.".to_string());
            } else {
                state.team_id = Some(entry.id.clone());
                state.status_notice = Some(format!("Bound team {}", entry.label));
            }
        }
        PickerKind::Skill => {
            state.toggle_skill(&entry.id);
        }
        PickerKind::Session => {
            spawn_load_session(client.clone(), entry.id, tx.clone());
        }
        PickerKind::Command => {
            execute_slash_command(
                parse_slash_command(&entry.id).unwrap_or(SlashCommand::Help),
                state,
                cfg,
                client,
                tx,
            );
        }
    }
}

pub(crate) fn open_picker(state: &mut AppState, kind: PickerKind) {
    let (title, entries) = match kind {
        PickerKind::Model => {
            let mut list = vec![
                PickerEntry {
                    id: "auto".into(),
                    label: "auto".into(),
                    detail: "smart gateway router".into(),
                    active: state.model == "auto",
                },
                PickerEntry {
                    id: "auto/coding".into(),
                    label: "auto/coding".into(),
                    detail: "coding-optimized combo".into(),
                    active: state.model == "auto/coding",
                },
                PickerEntry {
                    id: "auto/reasoning".into(),
                    label: "auto/reasoning".into(),
                    detail: "deep reasoning combo".into(),
                    active: state.model == "auto/reasoning",
                },
            ];
            for ag in &state.agents {
                let id = format!("agent/{}", ag.name);
                list.push(PickerEntry {
                    active: state.model == id,
                    id: id.clone(),
                    label: id,
                    detail: ag.description.clone().unwrap_or_else(|| ag.model.clone()),
                });
            }
            for m in &state.models {
                list.push(PickerEntry {
                    active: state.model == m.id,
                    id: m.id.clone(),
                    label: m.id.clone(),
                    detail: m.owned_by.clone(),
                });
            }
            ("Select Model or Agent", list)
        }
        PickerKind::Agent => {
            let list = state
                .agents
                .iter()
                .map(|a| PickerEntry {
                    id: a.name.clone(),
                    label: format!("agent/{}", a.name),
                    detail: a.description.clone().unwrap_or_else(|| a.model.clone()),
                    active: state.model == format!("agent/{}", a.name),
                })
                .collect();
            ("Select Agent", list)
        }
        PickerKind::Team => {
            let mut list = vec![PickerEntry {
                id: "__none__".into(),
                label: "None (single model/agent)".into(),
                detail: "disable team roster".into(),
                active: state.team_id.is_none(),
            }];
            for t in &state.teams {
                list.push(PickerEntry {
                    id: t.id.clone(),
                    label: t.name.clone(),
                    detail: format!("lead: {} ({} members)", t.lead, t.members.len()),
                    active: state.team_id.as_deref() == Some(t.id.as_str()),
                });
            }
            ("Select Team Roster", list)
        }
        PickerKind::Skill => {
            let mut list = vec![
                PickerEntry {
                    id: "*".into(),
                    label: "* (All enabled skills)".into(),
                    detail: "inject every enabled gateway skill".into(),
                    active: state.skills.iter().any(|s| s == "*"),
                },
                PickerEntry {
                    id: "clear".into(),
                    label: "Clear all skills".into(),
                    detail: "disable skill injection".into(),
                    active: state.skills.is_empty(),
                },
            ];
            for s in &state.available_skills {
                list.push(PickerEntry {
                    id: s.name.clone(),
                    label: format!("+{}", s.name),
                    detail: s.description.clone().unwrap_or_default(),
                    active: state.skills.iter().any(|x| x == &s.name),
                });
            }
            ("Toggle Skills (x-eay-skills)", list)
        }
        PickerKind::Session => {
            let list = state
                .sessions
                .iter()
                .map(|s| {
                    let sid = if s.session.is_empty() {
                        s.id.clone()
                    } else {
                        s.session.clone()
                    };
                    PickerEntry {
                        active: state.session_id == sid,
                        id: sid.clone(),
                        label: s.title.clone().unwrap_or(sid),
                        detail: format!("{} msgs", s.messages),
                    }
                })
                .collect();
            ("Resume Gateway Session", list)
        }
        PickerKind::Command => {
            let list = COMMAND_SPECS
                .iter()
                .map(|c| PickerEntry {
                    id: c.name.to_string(),
                    label: c.usage.to_string(),
                    detail: c.description.to_string(),
                    active: false,
                })
                .collect();
            ("Command Palette", list)
        }
    };

    state.modal = ActiveModal::Picker(PickerState {
        kind,
        title: title.to_string(),
        query: String::new(),
        entries,
        selected: 0,
    });
}

pub(crate) fn submit_input(
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
    active_cancel: &mut Option<CancellationToken>,
) {
    let raw = state.take_input();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }

    if let Some(cmd) = parse_slash_command(trimmed) {
        execute_slash_command(cmd, state, cfg, client, tx);
        return;
    }

    if state.streaming {
        state.status_notice = Some("Already streaming — press Esc to cancel first.".to_string());
        return;
    }

    let (run_id, wire_messages) = state.begin_user_turn(trimmed.to_string());
    let headers = ChatRequestHeaders {
        session_id: state.session_id.clone(),
        project_id: state.project.as_ref().map(|p| p.id.clone()),
        team_id: state.team_id.clone(),
        skills: state.skills.clone(),
        run_id,
        no_failover: state.no_failover,
    };

    let cancel = CancellationToken::new();
    *active_cancel = Some(cancel.clone());

    let stream_client = client.clone();
    let model = state.model.clone();
    let stream_tx = tx.clone();

    tokio::spawn(async move {
        let (chunk_tx, mut chunk_rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            stream_client
                .stream_chat(model, wire_messages, headers, cancel, chunk_tx)
                .await;
        });
        while let Some(chunk) = chunk_rx.recv().await {
            if stream_tx.send(AppEvent::Stream(chunk)).is_err() {
                break;
            }
        }
    });
}

pub(crate) fn cancel_active_stream(
    state: &mut AppState,
    client: &GatewayClient,
    active_cancel: &mut Option<CancellationToken>,
) {
    if let Some(tok) = active_cancel.take() {
        tok.cancel();
    }
    if let Some(run_id) = state.active_run_id.clone() {
        let c = client.clone();
        tokio::spawn(async move {
            let _ = c.cancel_run(&run_id).await;
        });
    }
}

fn execute_slash_command(
    cmd: SlashCommand,
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match cmd {
        SlashCommand::Model(Some(id)) => {
            state.model = id.clone();
            state.status_notice = Some(format!("Switched model to {id}"));
        }
        SlashCommand::Model(None) => open_picker(state, PickerKind::Model),
        SlashCommand::Agent(Some(name)) => {
            let target = if name.starts_with("agent/") {
                name
            } else {
                format!("agent/{name}")
            };
            state.model = target.clone();
            state.status_notice = Some(format!("Switched to {target}"));
        }
        SlashCommand::Agent(None) => open_picker(state, PickerKind::Agent),
        SlashCommand::Team(Some(arg)) => {
            if arg == "off" || arg == "none" || arg == "clear" {
                state.team_id = None;
                state.status_notice = Some("Cleared active team.".to_string());
            } else {
                let matched = state
                    .teams
                    .iter()
                    .find(|t| t.id == arg || t.name.eq_ignore_ascii_case(&arg))
                    .map(|t| t.id.clone())
                    .unwrap_or(arg);
                state.team_id = Some(matched.clone());
                state.status_notice = Some(format!("Bound team {matched}"));
            }
        }
        SlashCommand::Team(None) => open_picker(state, PickerKind::Team),
        SlashCommand::Skill(Some(arg)) => state.toggle_skill(&arg),
        SlashCommand::Skill(None) => open_picker(state, PickerKind::Skill),
        SlashCommand::Session(Some(sid)) => spawn_load_session(client.clone(), sid, tx.clone()),
        SlashCommand::Session(None) => open_picker(state, PickerKind::Session),
        SlashCommand::Project(arg) => {
            if arg.as_deref() == Some("bind") || state.project.is_none() {
                let name = state.cwd_display.clone();
                let root = cfg.cwd.to_string_lossy().to_string();
                let c = client.clone();
                let tx_c = tx.clone();
                tokio::spawn(async move {
                    let res = c
                        .create_project(&name, &root)
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx_c.send(AppEvent::ProjectRegistered(res));
                });
            } else if let Some(p) = &state.project {
                state.push_system_note(format!(
                    "Active project: {} ({}) · root: {}",
                    p.name,
                    p.id,
                    p.root.as_deref().unwrap_or("-")
                ));
            }
        }
        SlashCommand::Diff => {
            let content = capture_git_diff(&cfg.cwd);
            state.modal = ActiveModal::Diff(DiffModalState {
                title: format!("git diff · {}", state.cwd_display),
                content,
                scroll: 0,
            });
        }
        SlashCommand::Status => {
            let proj = state
                .project
                .as_ref()
                .map(|p| format!("{} ({})", p.name, p.id))
                .unwrap_or_else(|| "unbound (run /project bind)".to_string());
            let skills = if state.skills.is_empty() {
                "none".to_string()
            } else {
                state.skills.join(", ")
            };
            state.push_system_note(format!(
                "Gateway: {} ({} {})\nProject: {}\nSession: {}\nModel: {}\nTeam: {}\nSkills: {}\nTokens: {} (in {} / out {})",
                state.gateway_url,
                if state.gateway_ok { "ok" } else { "offline" },
                state.gateway_version,
                proj,
                state.session_id,
                state.model,
                state.team_id.as_deref().unwrap_or("none"),
                skills,
                state.total_tokens(),
                state.total_prompt_tokens,
                state.total_completion_tokens
            ));
        }
        SlashCommand::Clear => state.clear_session(),
        SlashCommand::Help => {
            let mut lines = vec!["Slash Commands:".to_string()];
            for spec in COMMAND_SPECS {
                lines.push(format!("  {:<18} {}", spec.usage, spec.description));
            }
            lines.push(String::new());
            lines.push(
                "Shortcuts: Enter send · Shift+Enter newline · Esc cancel · Ctrl+M model · Ctrl+K commands · Ctrl+O details · PgUp/PgDn scroll · Ctrl+C x2 exit".to_string(),
            );
            state.push_system_note(lines.join("\n"));
        }
        SlashCommand::Quit => state.should_quit = true,
        SlashCommand::Unknown(name) => {
            state.push_system_note(format!("Unknown command `{name}`. Type /help for options."));
        }
    }
}
