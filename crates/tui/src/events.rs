//! Results of background work, and how they change the state.

use tokio::sync::mpsc;

use eay_code_core::config::RuntimeConfig;
use eay_code_core::gateway::chat::StreamChunk;
use eay_code_core::gateway::projects::match_project_for_cwd;
use eay_code_core::gateway::types::{
    AgentItem, ApprovalItem, GatewayEvent, HealthResponse, ModelItem, ProjectItem, SessionDetail,
    SessionSummary, SkillItem, TeamItem,
};
use eay_code_core::gateway::GatewayClient;

use crate::app::state::{AppState, MessageRole, TranscriptMessage};

pub(crate) enum AppEvent {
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

pub(crate) fn spawn_bootstrap(client: GatewayClient, tx: mpsc::UnboundedSender<AppEvent>) {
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

pub(crate) fn spawn_load_session(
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

pub(crate) fn handle_app_event(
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
