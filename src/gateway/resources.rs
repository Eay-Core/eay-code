use anyhow::{Context, Result};
use serde_json::json;

use crate::gateway::types::{
    AgentItem, AgentsEnvelope, ApprovalItem, ApprovalsEnvelope, CreateProjectResponse,
    HealthResponse, ModelItem, ModelsEnvelope, ProjectItem, ProjectsEnvelope, SessionDetail,
    SessionSummary, SessionsEnvelope, SkillItem, SkillsEnvelope, TeamItem, TeamsEnvelope,
};
use crate::gateway::GatewayClient;

impl GatewayClient {
    pub async fn health(&self) -> Result<HealthResponse> {
        let resp = self
            .http
            .get(self.url("/health"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to connect to eay-gateway /health")?;
        if !resp.status().is_success() {
            anyhow::bail!("Gateway /health returned HTTP {}", resp.status());
        }
        resp.json::<HealthResponse>()
            .await
            .context("Invalid /health JSON payload")
    }

    pub async fn list_models(&self) -> Result<Vec<ModelItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/models"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/models")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/models failed with HTTP {}", resp.status());
        }
        let env: ModelsEnvelope = resp.json().await.context("Invalid /gateway/models JSON")?;
        Ok(env.models.into_iter().filter(|m| m.enabled).collect())
    }

    pub async fn list_agents(&self) -> Result<Vec<AgentItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/agents"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/agents")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/agents failed with HTTP {}", resp.status());
        }
        let env: AgentsEnvelope = resp.json().await.context("Invalid /gateway/agents JSON")?;
        Ok(env.agents.into_iter().filter(|a| a.enabled).collect())
    }

    pub async fn list_teams(&self) -> Result<Vec<TeamItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/teams"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/teams")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/teams failed with HTTP {}", resp.status());
        }
        let env: TeamsEnvelope = resp.json().await.context("Invalid /gateway/teams JSON")?;
        Ok(env.teams)
    }

    pub async fn list_skills(&self) -> Result<Vec<SkillItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/skills"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/skills")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/skills failed with HTTP {}", resp.status());
        }
        let env: SkillsEnvelope = resp.json().await.context("Invalid /gateway/skills JSON")?;
        Ok(env.skills.into_iter().filter(|s| s.enabled).collect())
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/projects"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/projects")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/projects failed with HTTP {}", resp.status());
        }
        let env: ProjectsEnvelope = resp
            .json()
            .await
            .context("Invalid /gateway/projects JSON")?;
        Ok(env.projects)
    }

    pub async fn create_project(&self, name: &str, root: &str) -> Result<ProjectItem> {
        let resp = self
            .http
            .post(self.url("/gateway/projects"))
            .headers(self.admin_headers())
            .json(&json!({ "name": name, "root": root }))
            .send()
            .await
            .context("Failed to register project with eay-gateway")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("POST /gateway/projects failed ({status}): {body}");
        }
        let parsed: CreateProjectResponse =
            resp.json().await.context("Invalid project response")?;
        parsed
            .into_project()
            .context("Gateway did not return a valid project object")
    }

    pub async fn list_sessions(&self) -> Result<Vec<SessionSummary>> {
        let resp = self
            .http
            .get(self.url("/gateway/sessions"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/sessions")?;
        if !resp.status().is_success() {
            anyhow::bail!("GET /gateway/sessions failed with HTTP {}", resp.status());
        }
        let env: SessionsEnvelope = resp
            .json()
            .await
            .context("Invalid /gateway/sessions JSON")?;
        Ok(env.sessions)
    }

    pub async fn get_session(&self, session_id: &str) -> Result<SessionDetail> {
        let resp = self
            .http
            .get(self.url(&format!("/gateway/sessions/{session_id}")))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch session detail")?;
        if !resp.status().is_success() {
            anyhow::bail!(
                "GET /gateway/sessions/{session_id} failed ({})",
                resp.status()
            );
        }
        resp.json::<SessionDetail>()
            .await
            .context("Invalid session detail JSON")
    }

    pub async fn list_approvals(&self) -> Result<Vec<ApprovalItem>> {
        let resp = self
            .http
            .get(self.url("/gateway/approvals"))
            .headers(self.admin_headers())
            .send()
            .await
            .context("Failed to fetch /gateway/approvals")?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let env: ApprovalsEnvelope = resp
            .json()
            .await
            .unwrap_or(ApprovalsEnvelope { approvals: vec![] });
        Ok(env.approvals)
    }

    pub async fn answer_approval(&self, approval_id: &str, approved: bool) -> Result<()> {
        let resp = self
            .http
            .post(self.url(&format!("/gateway/approvals/{approval_id}")))
            .headers(self.admin_headers())
            .json(&json!({ "approved": approved }))
            .send()
            .await
            .context("Failed to answer approval")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("POST /gateway/approvals/{approval_id} failed ({status}): {body}");
        }
        Ok(())
    }

    pub async fn cancel_run(&self, run_id: &str) -> Result<()> {
        let _ = self
            .http
            .post(self.url(&format!("/gateway/subagents/{run_id}/cancel")))
            .headers(self.admin_headers())
            .send()
            .await;
        Ok(())
    }
}
