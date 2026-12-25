#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HealthResponse {
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelsEnvelope {
    #[serde(default)]
    pub models: Vec<ModelItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelItem {
    pub id: String,
    #[serde(default)]
    pub owned_by: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentsEnvelope {
    #[serde(default)]
    pub agents: Vec<AgentItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentItem {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TeamsEnvelope {
    #[serde(default)]
    pub teams: Vec<TeamItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TeamItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lead: String,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkillsEnvelope {
    #[serde(default)]
    pub skills: Vec<SkillItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkillItem {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectsEnvelope {
    #[serde(default)]
    pub projects: Vec<ProjectItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateProjectResponse {
    #[serde(default)]
    pub project: Option<ProjectItem>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub root: Option<String>,
}

impl CreateProjectResponse {
    pub fn into_project(self) -> Option<ProjectItem> {
        if let Some(p) = self.project {
            return Some(p);
        }
        Some(ProjectItem {
            id: self.id?,
            name: self.name.unwrap_or_else(|| "project".to_string()),
            root: self.root,
            instructions: None,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionsEnvelope {
    #[serde(default)]
    pub sessions: Vec<SessionSummary>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default)]
    pub messages: usize,
    #[serde(default)]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionDetail {
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default)]
    pub messages: Vec<SessionMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionMessage {
    pub role: String,
    #[serde(default)]
    pub content: Value,
}

impl SessionMessage {
    pub fn text(&self) -> String {
        match &self.content {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalsEnvelope {
    #[serde(default)]
    pub approvals: Vec<ApprovalItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalItem {
    pub id: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub args: Option<Value>,
    #[serde(default)]
    pub expires_at: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct GatewayEvent {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub meta: Option<EventMeta>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct EventMeta {
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub added: Option<u64>,
    #[serde(default)]
    pub removed: Option<u64>,
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub expires_at: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<WireMessage>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_options: Option<StreamOptions>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StreamOptions {
    pub include_usage: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct ChatRequestHeaders {
    pub session_id: String,
    pub project_id: Option<String>,
    pub team_id: Option<String>,
    pub skills: Vec<String>,
    pub run_id: String,
    pub no_failover: bool,
}

fn default_true() -> bool {
    true
}
