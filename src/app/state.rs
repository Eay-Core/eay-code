use std::time::Instant;

use uuid::Uuid;

use crate::config::RuntimeConfig;
use crate::gateway::chat::StreamChunk;
use crate::gateway::types::{
    AgentItem, ApprovalItem, GatewayEvent, HealthResponse, ModelItem, ProjectItem, SessionSummary,
    SkillItem, TeamItem, Usage, WireMessage,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageRole {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone)]
pub struct ToolStep {
    pub tool: String,
    pub detail: String,
    pub done: bool,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct TranscriptMessage {
    pub role: MessageRole,
    pub content: String,
    pub reasoning: String,
    pub model: Option<String>,
    pub duration_ms: Option<u64>,
    pub tokens: Option<u64>,
    pub tools: Vec<ToolStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerKind {
    Model,
    Agent,
    Team,
    Skill,
    Session,
    Command,
}

#[derive(Debug, Clone)]
pub struct PickerEntry {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct PickerState {
    pub kind: PickerKind,
    pub title: String,
    pub query: String,
    pub entries: Vec<PickerEntry>,
    pub selected: usize,
}

impl PickerState {
    pub fn filtered(&self) -> Vec<&PickerEntry> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return self.entries.iter().collect();
        }
        self.entries
            .iter()
            .filter(|e| {
                e.label.to_lowercase().contains(&q)
                    || e.detail.to_lowercase().contains(&q)
                    || e.id.to_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn move_up(&mut self) {
        let len = self.filtered().len();
        if len == 0 {
            self.selected = 0;
        } else if self.selected == 0 {
            self.selected = len - 1;
        } else {
            self.selected -= 1;
        }
    }

    pub fn move_down(&mut self) {
        let len = self.filtered().len();
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = (self.selected + 1) % len;
        }
    }

    pub fn selected_entry(&self) -> Option<PickerEntry> {
        let items = self.filtered();
        items
            .get(self.selected.min(items.len().saturating_sub(1)))
            .copied()
            .cloned()
    }
}

#[derive(Debug, Clone)]
pub struct DiffModalState {
    pub title: String,
    pub content: String,
    pub scroll: u16,
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    None,
    Picker(PickerState),
    Approval(ApprovalItem),
    Diff(DiffModalState),
}

pub struct AppState {
    pub gateway_url: String,
    pub gateway_ok: bool,
    pub gateway_version: String,
    pub gateway_error: Option<String>,

    pub cwd_display: String,
    pub git_branch: Option<String>,
    pub project: Option<ProjectItem>,

    pub session_id: String,
    pub model: String,
    pub team_id: Option<String>,
    pub skills: Vec<String>,
    pub no_failover: bool,

    // Cached gateway catalogs for pickers
    pub models: Vec<ModelItem>,
    pub agents: Vec<AgentItem>,
    pub teams: Vec<TeamItem>,
    pub available_skills: Vec<SkillItem>,
    pub sessions: Vec<SessionSummary>,

    // Conversation & streaming state
    pub messages: Vec<TranscriptMessage>,
    pub streaming: bool,
    pub active_run_id: Option<String>,
    pub stream_started_at: Option<Instant>,
    pub show_details: bool,

    // Token counters
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,

    // Input & scroll
    pub input: String,
    pub cursor_byte: usize,
    pub scroll_from_bottom: u16,
    pub auto_follow: bool,

    // Overlays & status
    pub modal: ActiveModal,
    pub pending_approvals: Vec<ApprovalItem>,
    pub status_notice: Option<String>,
    pub last_ctrl_c: Option<Instant>,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(cfg: &RuntimeConfig, git_branch: Option<String>) -> Self {
        let session_id = cfg
            .resume
            .as_ref()
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(new_session_id);

        let cwd_display = cfg
            .cwd
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_string();

        Self {
            gateway_url: cfg.gateway_url.clone(),
            gateway_ok: false,
            gateway_version: String::new(),
            gateway_error: None,
            cwd_display,
            git_branch,
            project: None,
            session_id,
            model: cfg.model.clone(),
            team_id: cfg.team_id.clone(),
            skills: cfg.skills.clone(),
            no_failover: cfg.no_failover,
            models: Vec::new(),
            agents: Vec::new(),
            teams: Vec::new(),
            available_skills: Vec::new(),
            sessions: Vec::new(),
            messages: Vec::new(),
            streaming: false,
            active_run_id: None,
            stream_started_at: None,
            show_details: false,
            total_prompt_tokens: 0,
            total_completion_tokens: 0,
            input: String::new(),
            cursor_byte: 0,
            scroll_from_bottom: 0,
            auto_follow: true,
            modal: ActiveModal::None,
            pending_approvals: Vec::new(),
            status_notice: None,
            last_ctrl_c: None,
            should_quit: false,
        }
    }

    pub fn set_health(&mut self, health: Result<HealthResponse, String>) {
        match health {
            Ok(h) => {
                self.gateway_ok = h.status == "ok" || !h.version.is_empty();
                self.gateway_version = h.version;
                self.gateway_error = None;
            }
            Err(err) => {
                self.gateway_ok = false;
                self.gateway_error = Some(err);
            }
        }
    }

    pub fn push_system_note(&mut self, text: impl Into<String>) {
        self.messages.push(TranscriptMessage {
            role: MessageRole::System,
            content: text.into(),
            reasoning: String::new(),
            model: None,
            duration_ms: None,
            tokens: None,
            tools: Vec::new(),
        });
        self.scroll_to_bottom();
    }

    pub fn begin_user_turn(&mut self, prompt: String) -> (String, Vec<WireMessage>) {
        self.messages.push(TranscriptMessage {
            role: MessageRole::User,
            content: prompt,
            reasoning: String::new(),
            model: None,
            duration_ms: None,
            tokens: None,
            tools: Vec::new(),
        });

        let wire: Vec<WireMessage> = self
            .messages
            .iter()
            .filter(|m| m.role != MessageRole::System)
            .map(|m| WireMessage {
                role: match m.role {
                    MessageRole::User => "user".to_string(),
                    MessageRole::Assistant => "assistant".to_string(),
                    MessageRole::System => "system".to_string(),
                },
                content: m.content.clone(),
            })
            .collect();

        self.messages.push(TranscriptMessage {
            role: MessageRole::Assistant,
            content: String::new(),
            reasoning: String::new(),
            model: Some(self.model.clone()),
            duration_ms: None,
            tokens: None,
            tools: Vec::new(),
        });

        let run_id = format!("run_{}", &Uuid::new_v4().simple().to_string()[..12]);
        self.streaming = true;
        self.active_run_id = Some(run_id.clone());
        self.stream_started_at = Some(Instant::now());
        self.status_notice = None;
        self.scroll_to_bottom();
        (run_id, wire)
    }

    pub fn apply_stream_chunk(&mut self, chunk: StreamChunk) {
        match chunk {
            StreamChunk::Delta(text) => {
                if let Some(last) = self.messages.last_mut() {
                    if last.role == MessageRole::Assistant {
                        last.content.push_str(&text);
                    }
                }
                if self.auto_follow {
                    self.scroll_from_bottom = 0;
                }
            }
            StreamChunk::Reasoning(text) => {
                if let Some(last) = self.messages.last_mut() {
                    if last.role == MessageRole::Assistant {
                        last.reasoning.push_str(&text);
                    }
                }
            }
            StreamChunk::Model(m) => {
                if let Some(last) = self.messages.last_mut() {
                    if last.role == MessageRole::Assistant {
                        last.model = Some(m);
                    }
                }
            }
            StreamChunk::Usage(usage) => {
                self.apply_usage(&usage);
            }
            StreamChunk::Done => {
                self.finish_stream(None);
            }
            StreamChunk::Cancelled => {
                if let Some(last) = self.messages.last_mut() {
                    if last.role == MessageRole::Assistant && last.content.trim().is_empty() {
                        last.content = "_Generation stopped._".to_string();
                    }
                }
                self.finish_stream(Some("Generation stopped."));
            }
            StreamChunk::Error(err) => {
                if let Some(last) = self.messages.last_mut() {
                    if last.role == MessageRole::Assistant {
                        if !last.content.is_empty() {
                            last.content.push_str("\n\n");
                        }
                        last.content.push_str(&format!("**Error:** {err}"));
                    }
                }
                self.finish_stream(Some(&err));
            }
        }
    }

    fn apply_usage(&mut self, usage: &Usage) {
        self.total_prompt_tokens += usage.prompt_tokens;
        self.total_completion_tokens += usage.completion_tokens;
        let total = if usage.total_tokens > 0 {
            usage.total_tokens
        } else {
            usage.prompt_tokens + usage.completion_tokens
        };
        if let Some(last) = self.messages.last_mut() {
            if last.role == MessageRole::Assistant {
                last.tokens = Some(total);
            }
        }
    }

    fn finish_stream(&mut self, notice: Option<&str>) {
        let elapsed_ms = self
            .stream_started_at
            .map(|t| t.elapsed().as_millis() as u64);
        if let Some(last) = self.messages.last_mut() {
            if last.role == MessageRole::Assistant {
                last.duration_ms = elapsed_ms;
                for tool in &mut last.tools {
                    tool.done = true;
                }
            }
        }
        self.streaming = false;
        self.active_run_id = None;
        self.stream_started_at = None;
        if let Some(msg) = notice {
            self.status_notice = Some(msg.to_string());
        }
    }

    pub fn apply_gateway_event(&mut self, ev: &GatewayEvent) {
        if !self.streaming {
            return;
        }
        if let (Some(active), Some(ev_run)) = (&self.active_run_id, &ev.run_id) {
            if ev_run != active && ev.parent_id.as_deref() != Some(active.as_str()) {
                return;
            }
        }

        let Some(last) = self.messages.last_mut() else {
            return;
        };
        if last.role != MessageRole::Assistant {
            return;
        }

        let phase = ev.phase.as_str();
        if phase == "calling_tool" || ev.tool.is_some() {
            let tool_name = ev
                .tool
                .clone()
                .or_else(|| ev.meta.as_ref().and_then(|m| m.action.clone()))
                .unwrap_or_else(|| "tool".to_string());
            let detail = ev
                .meta
                .as_ref()
                .and_then(|m| m.file.clone().or_else(|| m.command.clone()))
                .or_else(|| ev.message.clone())
                .unwrap_or_default();
            let duration_ms = ev.meta.as_ref().and_then(|m| m.duration_ms);

            if let Some(prev) = last.tools.last_mut() {
                if !prev.done && prev.tool == tool_name && prev.detail == detail {
                    prev.duration_ms = duration_ms.or(prev.duration_ms);
                    return;
                }
                prev.done = true;
            }
            last.tools.push(ToolStep {
                tool: tool_name,
                detail,
                done: false,
                duration_ms,
            });
        } else if phase == "completed" || phase == "failed" {
            for t in &mut last.tools {
                t.done = true;
            }
        }
    }

    pub fn enqueue_approval(&mut self, item: ApprovalItem) {
        if self.pending_approvals.iter().any(|a| a.id == item.id) {
            return;
        }
        if let ActiveModal::Approval(curr) = &self.modal {
            if curr.id == item.id {
                return;
            }
        }
        if matches!(self.modal, ActiveModal::None) {
            self.modal = ActiveModal::Approval(item);
        } else {
            self.pending_approvals.push(item);
        }
    }

    pub fn pop_next_approval(&mut self) {
        if let Some(next) = self.pending_approvals.first().cloned() {
            self.pending_approvals.remove(0);
            self.modal = ActiveModal::Approval(next);
        } else {
            self.modal = ActiveModal::None;
        }
    }

    pub fn toggle_skill(&mut self, skill: &str) {
        let clean = skill.trim().trim_start_matches('+');
        if clean.is_empty() {
            return;
        }
        if clean == "clear" || clean == "none" {
            self.skills.clear();
            self.status_notice = Some("Cleared active skills.".to_string());
            return;
        }
        if clean == "*" {
            if self.skills.iter().any(|s| s == "*") {
                self.skills.retain(|s| s != "*");
                self.status_notice = Some("Disabled wildcard skills (*).".to_string());
            } else {
                self.skills = vec!["*".to_string()];
                self.status_notice = Some("Enabled all gateway skills (*).".to_string());
            }
            return;
        }
        if let Some(pos) = self.skills.iter().position(|s| s == clean) {
            self.skills.remove(pos);
            self.status_notice = Some(format!("Removed skill +{clean}"));
        } else {
            self.skills.retain(|s| s != "*");
            self.skills.push(clean.to_string());
            self.status_notice = Some(format!("Enabled skill +{clean}"));
        }
    }

    pub fn clear_session(&mut self) {
        self.messages.clear();
        self.session_id = new_session_id();
        self.total_prompt_tokens = 0;
        self.total_completion_tokens = 0;
        self.scroll_from_bottom = 0;
        self.auto_follow = true;
        self.status_notice = Some(format!("Started fresh session {}", self.session_id));
    }

    pub fn total_tokens(&self) -> u64 {
        self.total_prompt_tokens + self.total_completion_tokens
    }

    pub fn insert_char(&mut self, c: char) {
        self.input.insert(self.cursor_byte, c);
        self.cursor_byte += c.len_utf8();
    }

    pub fn backspace(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        let prev = self.input[..self.cursor_byte]
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        self.input.drain(prev..self.cursor_byte);
        self.cursor_byte = prev;
    }

    pub fn move_cursor_left(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        self.cursor_byte = self.input[..self.cursor_byte]
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(0);
    }

    pub fn move_cursor_right(&mut self) {
        if self.cursor_byte >= self.input.len() {
            return;
        }
        if let Some(ch) = self.input[self.cursor_byte..].chars().next() {
            self.cursor_byte += ch.len_utf8();
        }
    }

    pub fn take_input(&mut self) -> String {
        self.cursor_byte = 0;
        std::mem::take(&mut self.input)
    }

    pub fn scroll_up(&mut self, lines: u16) {
        self.auto_follow = false;
        self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(lines);
    }

    pub fn scroll_down(&mut self, lines: u16) {
        self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(lines);
        if self.scroll_from_bottom == 0 {
            self.auto_follow = true;
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll_from_bottom = 0;
        self.auto_follow = true;
    }
}

pub fn new_session_id() -> String {
    format!("code_{}", &Uuid::new_v4().simple().to_string()[..10])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CliArgs, FileConfig};
    use clap::Parser;

    fn test_state() -> AppState {
        let cli = CliArgs::parse_from(["eay-code"]);
        let cfg = RuntimeConfig::from_parts(&cli, &FileConfig::default());
        AppState::new(&cfg, Some("main".into()))
    }

    #[test]
    fn streams_deltas_usage_and_finishes_cleanly() {
        let mut st = test_state();
        let (_run_id, wire) = st.begin_user_turn("hello".into());
        assert_eq!(wire.len(), 1);
        assert!(st.streaming);

        st.apply_stream_chunk(StreamChunk::Model("cc/claude-sonnet".into()));
        st.apply_stream_chunk(StreamChunk::Delta("Hi ".into()));
        st.apply_stream_chunk(StreamChunk::Delta("there!".into()));
        st.apply_stream_chunk(StreamChunk::Usage(Usage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
        }));
        st.apply_stream_chunk(StreamChunk::Done);

        assert!(!st.streaming);
        assert_eq!(st.total_tokens(), 15);
        assert_eq!(
            st.messages.last().map(|m| m.content.as_str()),
            Some("Hi there!")
        );
    }

    #[test]
    fn toggles_skills_and_wildcard() {
        let mut st = test_state();
        st.toggle_skill("+concise");
        assert_eq!(st.skills, vec!["concise"]);
        st.toggle_skill("*");
        assert_eq!(st.skills, vec!["*"]);
        st.toggle_skill("rust");
        assert_eq!(st.skills, vec!["rust"]);
        st.toggle_skill("rust");
        assert!(st.skills.is_empty());
    }
}
