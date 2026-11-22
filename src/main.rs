mod app;
mod config;
mod gateway;
mod ui;

use std::io::{self, IsTerminal};
use std::time::{Duration, Instant};

use anyhow::Result;
use clap::Parser;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEvent, KeyModifiers,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::app::commands::{parse_slash_command, SlashCommand, COMMAND_SPECS};
use crate::app::headless::run_headless;
use crate::app::state::{
    ActiveModal, AppState, DiffModalState, MessageRole, PickerEntry, PickerKind, PickerState,
    TranscriptMessage,
};
use crate::config::{CliArgs, RuntimeConfig};
use crate::gateway::chat::StreamChunk;
use crate::gateway::events::subscribe_gateway_events;
use crate::gateway::projects::{capture_git_diff, detect_git_branch, match_project_for_cwd};
use crate::gateway::types::{
    AgentItem, ApprovalItem, ChatRequestHeaders, GatewayEvent, HealthResponse, ModelItem,
    ProjectItem, SessionDetail, SessionSummary, SkillItem, TeamItem,
};
use crate::gateway::GatewayClient;

enum AppEvent {
    Health(Result<HealthResponse, String>),
    Catalog {
        models: Vec<ModelItem>,
        agents: Vec<AgentItem>,
        teams: Vec<TeamItem>,
        skills: Vec<SkillItem>,
        projects: Vec<ProjectItem>,
        sessions: Vec<SessionSummary>,
    },
    ProjectRegistered(Result<ProjectItem, String>),
    SessionLoaded(Result<(String, SessionDetail), String>),
    Stream(StreamChunk),
    GatewayEvent(Box<GatewayEvent>),
    Approvals(Vec<ApprovalItem>),
    ApprovalAnswered(Result<String, String>),
}

/// RAII guard that guarantees terminal restoration on normal exit, error, or panic.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
    }
}

#[tokio::main]
async fn main() {
    let cli = CliArgs::parse();
    let cfg = RuntimeConfig::load(&cli);
    let client = GatewayClient::new(
        cfg.gateway_url.clone(),
        cfg.admin_token.clone(),
        cfg.virtual_key.clone(),
    );

    // Headless mode when -p/--prompt is provided or stdin is piped without a TTY
    if cfg.prompt.is_some() || !io::stdin().is_terminal() {
        let code = run_headless(&cfg, &client).await;
        std::process::exit(code);
    }

    if let Err(err) = run_tui(cfg, client).await {
        eprintln!("eay-code fatal error: {err:#}");
        std::process::exit(1);
    }
}

async fn run_tui(cfg: RuntimeConfig, client: GatewayClient) -> Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let git_branch = detect_git_branch(&cfg.cwd);
    let mut state = AppState::new(&cfg, git_branch);

    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    let bg_cancel = CancellationToken::new();

    // 1. Initial health + catalog hydration
    spawn_bootstrap(client.clone(), tx.clone());

    // 2. Background /gateway/events SSE subscriber
    {
        let ev_client = client.clone();
        let ev_cancel = bg_cancel.clone();
        let ev_tx = tx.clone();
        tokio::spawn(async move {
            let (raw_tx, mut raw_rx) = mpsc::unbounded_channel();
            tokio::spawn(subscribe_gateway_events(ev_client, ev_cancel, raw_tx));
            while let Some(ev) = raw_rx.recv().await {
                if ev_tx.send(AppEvent::GatewayEvent(Box::new(ev))).is_err() {
                    break;
                }
            }
        });
    }

    // 3. Background approval watcher (only polls while streaming or every 2s)
    {
        let apr_client = client.clone();
        let apr_cancel = bg_cancel.clone();
        let apr_tx = tx.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(1200));
            loop {
                tokio::select! {
                    _ = apr_cancel.cancelled() => break,
                    _ = interval.tick() => {
                        if let Ok(items) = apr_client.list_approvals().await {
                            if !items.is_empty() && apr_tx.send(AppEvent::Approvals(items)).is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });
    }

    // Resume explicit session if requested
    if let Some(resume_id) = cfg.resume.as_ref().filter(|s| !s.is_empty()) {
        spawn_load_session(client.clone(), resume_id.clone(), tx.clone());
    }

    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    let mut active_stream_cancel: Option<CancellationToken> = None;

    while !state.should_quit {
        terminal.draw(|frame| ui::draw(frame, &state))?;

        tokio::select! {
            _ = tick.tick() => {}
            maybe_term = term_events.next() => {
                if let Some(Ok(ev)) = maybe_term {
                    handle_terminal_event(
                        ev,
                        &mut state,
                        &cfg,
                        &client,
                        &tx,
                        &mut active_stream_cancel,
                    );
                }
            }
            maybe_app = rx.recv() => {
                if let Some(app_ev) = maybe_app {
                    handle_app_event(app_ev, &mut state, &cfg, &client, &tx);
                    if !state.streaming {
                        active_stream_cancel = None;
                    }
                }
            }
        }
    }

    bg_cancel.cancel();
    if let Some(tok) = active_stream_cancel.take() {
        tok.cancel();
    }
    Ok(())
}

fn spawn_bootstrap(client: GatewayClient, tx: mpsc::UnboundedSender<AppEvent>) {
    tokio::spawn(async move {
        let health = client.health().await.map_err(|e| e.to_string());
        let ok = health.is_ok();
        let _ = tx.send(AppEvent::Health(health));
        if !ok {
            return;
        }
        let (models, agents, teams, skills, projects, sessions) = tokio::join!(
            client.list_models(),
            client.list_agents(),
            client.list_teams(),
            client.list_skills(),
            client.list_projects(),
            client.list_sessions(),
        );
        let _ = tx.send(AppEvent::Catalog {
            models: models.unwrap_or_default(),
            agents: agents.unwrap_or_default(),
            teams: teams.unwrap_or_default(),
            skills: skills.unwrap_or_default(),
            projects: projects.unwrap_or_default(),
            sessions: sessions.unwrap_or_default(),
        });
    });
}

fn spawn_load_session(
    client: GatewayClient,
    session_id: String,
    tx: mpsc::UnboundedSender<AppEvent>,
) {
    tokio::spawn(async move {
        let res = client
            .get_session(&session_id)
            .await
            .map(|detail| (session_id.clone(), detail))
            .map_err(|e| e.to_string());
        let _ = tx.send(AppEvent::SessionLoaded(res));
    });
}

fn handle_app_event(
    ev: AppEvent,
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match ev {
        AppEvent::Health(res) => state.set_health(res),
        AppEvent::Catalog {
            models,
            agents,
            teams,
            skills,
            projects,
            sessions,
        } => {
            state.models = models;
            state.agents = agents;
            state.teams = teams;
            state.available_skills = skills;
            if let Some(explicit) = &cfg.explicit_project_id {
                state.project = projects.iter().find(|p| &p.id == explicit).cloned();
            } else {
                state.project = match_project_for_cwd(&cfg.cwd, &projects);
            }
            // If `--resume` passed without value, auto-load most recent session for this project
            if cfg.resume.as_deref() == Some("") && state.messages.is_empty() {
                if let Some(latest) = sessions.first() {
                    let sid = if latest.session.is_empty() {
                        latest.id.clone()
                    } else {
                        latest.session.clone()
                    };
                    spawn_load_session(client.clone(), sid, tx.clone());
                }
            }
            state.sessions = sessions;
        }
        AppEvent::ProjectRegistered(res) => match res {
            Ok(proj) => {
                state.status_notice = Some(format!("Bound project {} ({})", proj.name, proj.id));
                state.project = Some(proj);
            }
            Err(err) => {
                state.push_system_note(format!("Failed to register project: {err}"));
            }
        },
        AppEvent::SessionLoaded(res) => match res {
            Ok((sid, detail)) => {
                state.session_id = detail.session.unwrap_or(sid);
                if let Some(team) = detail.team {
                    state.team_id = Some(team);
                }
                state.messages = detail
                    .messages
                    .into_iter()
                    .filter(|m| m.role == "user" || m.role == "assistant")
                    .map(|m| TranscriptMessage {
                        role: if m.role == "user" {
                            MessageRole::User
                        } else {
                            MessageRole::Assistant
                        },
                        content: m.text(),
                        reasoning: String::new(),
                        model: None,
                        duration_ms: None,
                        tokens: None,
                        tools: Vec::new(),
                    })
                    .collect();
                state.scroll_to_bottom();
                state.status_notice = Some(format!("Resumed session {}", state.session_id));
            }
            Err(err) => {
                state.push_system_note(format!("Could not load session: {err}"));
            }
        },
        AppEvent::Stream(chunk) => state.apply_stream_chunk(chunk),
        AppEvent::GatewayEvent(gev) => state.apply_gateway_event(&gev),
        AppEvent::Approvals(items) => {
            for item in items {
                state.enqueue_approval(item);
            }
        }
        AppEvent::ApprovalAnswered(res) => match res {
            Ok(msg) => state.status_notice = Some(msg),
            Err(err) => state.push_system_note(format!("Approval failed: {err}")),
        },
    }
}

fn handle_terminal_event(
    ev: Event,
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
    active_cancel: &mut Option<CancellationToken>,
) {
    match ev {
        Event::Mouse(m) => match m.kind {
            MouseEventKind::ScrollUp => state.scroll_up(3),
            MouseEventKind::ScrollDown => state.scroll_down(3),
            _ => {}
        },
        Event::Key(key) => {
            // Modal intercepts keys first
            if !matches!(state.modal, ActiveModal::None) {
                handle_modal_key(key, state, cfg, client, tx);
                return;
            }

            // Global shortcuts
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                match key.code {
                    KeyCode::Char('c') => {
                        if state.streaming {
                            cancel_active_stream(state, client, active_cancel);
                        } else if state
                            .last_ctrl_c
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                        {
                            state.should_quit = true;
                        } else {
                            state.last_ctrl_c = Some(Instant::now());
                            state.status_notice = Some("Press Ctrl+C again to exit.".to_string());
                        }
                        return;
                    }
                    KeyCode::Char('m') => {
                        open_picker(state, PickerKind::Model);
                        return;
                    }
                    KeyCode::Char('k') => {
                        open_picker(state, PickerKind::Command);
                        return;
                    }
                    KeyCode::Char('o') => {
                        state.show_details = !state.show_details;
                        state.status_notice = Some(if state.show_details {
                            "Expanded reasoning & tool steps.".to_string()
                        } else {
                            "Collapsed reasoning & tool steps.".to_string()
                        });
                        return;
                    }
                    _ => {}
                }
            }

            match key.code {
                KeyCode::Esc => {
                    if state.streaming {
                        cancel_active_stream(state, client, active_cancel);
                    }
                }
                KeyCode::PageUp => state.scroll_up(10),
                KeyCode::PageDown => state.scroll_down(10),
                KeyCode::Enter => {
                    if key.modifiers.contains(KeyModifiers::SHIFT)
                        || key.modifiers.contains(KeyModifiers::ALT)
                    {
                        state.insert_char('\n');
                    } else {
                        submit_input(state, cfg, client, tx, active_cancel);
                    }
                }
                KeyCode::Backspace => state.backspace(),
                KeyCode::Left => state.move_cursor_left(),
                KeyCode::Right => state.move_cursor_right(),
                KeyCode::Home => state.cursor_byte = 0,
                KeyCode::End => state.cursor_byte = state.input.len(),
                KeyCode::Char(c) => state.insert_char(c),
                _ => {}
            }
        }
        _ => {}
    }
}

fn handle_modal_key(
    key: KeyEvent,
    state: &mut AppState,
    cfg: &RuntimeConfig,
    client: &GatewayClient,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match &mut state.modal {
        ActiveModal::None => {}
        ActiveModal::Diff(diff) => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => state.modal = ActiveModal::None,
            KeyCode::Up | KeyCode::Char('k') => diff.scroll = diff.scroll.saturating_sub(2),
            KeyCode::Down | KeyCode::Char('j') => diff.scroll = diff.scroll.saturating_add(2),
            KeyCode::PageUp => diff.scroll = diff.scroll.saturating_sub(15),
            KeyCode::PageDown => diff.scroll = diff.scroll.saturating_add(15),
            _ => {}
        },
        ActiveModal::Approval(apr) => {
            let approval_id = apr.id.clone();
            let tool_name = apr.tool.clone();
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    state.pop_next_approval();
                    let c = client.clone();
                    let tx_c = tx.clone();
                    tokio::spawn(async move {
                        let res = c
                            .answer_approval(&approval_id, true)
                            .await
                            .map(|_| format!("Approved {tool_name}"))
                            .map_err(|e| e.to_string());
                        let _ = tx_c.send(AppEvent::ApprovalAnswered(res));
                    });
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    state.pop_next_approval();
                    let c = client.clone();
                    let tx_c = tx.clone();
                    tokio::spawn(async move {
                        let res = c
                            .answer_approval(&approval_id, false)
                            .await
                            .map(|_| format!("Denied {tool_name}"))
                            .map_err(|e| e.to_string());
                        let _ = tx_c.send(AppEvent::ApprovalAnswered(res));
                    });
                }
                _ => {}
            }
        }
        ActiveModal::Picker(picker) => match key.code {
            KeyCode::Esc => state.modal = ActiveModal::None,
            KeyCode::Up => picker.move_up(),
            KeyCode::Down => picker.move_down(),
            KeyCode::Backspace => {
                picker.query.pop();
                picker.selected = 0;
            }
            KeyCode::Char(c) => {
                picker.query.push(c);
                picker.selected = 0;
            }
            KeyCode::Enter => {
                let kind = picker.kind.clone();
                let picked = picker.selected_entry();
                state.modal = ActiveModal::None;
                if let Some(entry) = picked {
                    apply_picker_selection(kind, entry, state, cfg, client, tx);
                }
            }
            _ => {}
        },
    }
}

fn apply_picker_selection(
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

fn open_picker(state: &mut AppState, kind: PickerKind) {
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

fn submit_input(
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

fn cancel_active_stream(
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
