pub mod chat;
pub mod events;
pub mod projects;
pub mod resources;
pub mod types;

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};

use crate::gateway::types::ChatRequestHeaders;

#[derive(Debug, Clone)]
pub struct GatewayClient {
    pub base_url: String,
    pub admin_token: String,
    pub virtual_key: String,
    pub(crate) http: reqwest::Client,
}

impl GatewayClient {
    pub fn new(base_url: impl Into<String>, admin_token: String, virtual_key: String) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            admin_token,
            virtual_key,
            http,
        }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    pub(crate) fn admin_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static("x-eay-source"),
            HeaderValue::from_static("eay-code"),
        );
        headers.insert(
            HeaderName::from_static("x-eay-app"),
            HeaderValue::from_static("eay-code"),
        );
        if !self.admin_token.trim().is_empty() {
            if let Ok(val) = HeaderValue::from_str(self.admin_token.trim()) {
                headers.insert(HeaderName::from_static("x-admin-token"), val);
            }
        }
        if !self.virtual_key.trim().is_empty() {
            if let Ok(val) = HeaderValue::from_str(&format!("Bearer {}", self.virtual_key.trim())) {
                headers.insert(AUTHORIZATION, val);
            }
        }
        headers
    }

    pub(crate) fn chat_headers(&self, opts: &ChatRequestHeaders) -> HeaderMap {
        let mut headers = self.admin_headers();
        insert_header(&mut headers, "x-eay-session-id", &opts.session_id);
        insert_header(&mut headers, "x-eay-run-id", &opts.run_id);
        if let Some(pid) = &opts.project_id {
            insert_header(&mut headers, "x-eay-project", pid);
        }
        if let Some(tid) = &opts.team_id {
            insert_header(&mut headers, "x-eay-team", tid);
        }
        if !opts.skills.is_empty() {
            insert_header(&mut headers, "x-eay-skills", &opts.skills.join(","));
        }
        if opts.no_failover {
            insert_header(&mut headers, "x-eay-no-failover", "1");
        }
        headers
    }
}

fn insert_header(map: &mut HeaderMap, name: &'static str, value: &str) {
    if value.trim().is_empty() {
        return;
    }
    if let Ok(val) = HeaderValue::from_str(value.trim()) {
        map.insert(HeaderName::from_static(name), val);
    }
}
