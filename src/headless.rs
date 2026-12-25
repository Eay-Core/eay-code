use std::io::{self, IsTerminal, Read, Write};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use eay_code_core::config::RuntimeConfig;
use eay_code_core::gateway::chat::StreamChunk;
use eay_code_core::gateway::projects::match_project_for_cwd;
use eay_code_core::gateway::types::{ChatRequestHeaders, Usage, WireMessage};
use eay_code_core::gateway::GatewayClient;
use eay_code_core::session::new_session_id;

/// Execute non-interactive headless mode (`eay-code -p "..."`).
/// Returns process exit code: 0 (ok), 1 (gateway/model error), 2 (invalid input).
pub async fn run_headless(cfg: &RuntimeConfig, client: &GatewayClient) -> i32 {
    let mut prompt = cfg.prompt.clone().unwrap_or_default();

    // Read piped stdin if available and prepend as context
    if !io::stdin().is_terminal() {
        let mut stdin_buf = String::new();
        if io::stdin().read_to_string(&mut stdin_buf).is_ok() && !stdin_buf.trim().is_empty() {
            if prompt.trim().is_empty() {
                prompt = stdin_buf;
            } else {
                prompt = format!("{prompt}\n\n---\n\n{stdin_buf}");
            }
        }
    }

    if prompt.trim().is_empty() {
        eprintln!("eay-code: empty prompt");
        return 2;
    }

    // Resolve project binding if possible
    let project_id = if let Some(explicit) = &cfg.explicit_project_id {
        Some(explicit.clone())
    } else if let Ok(projects) = client.list_projects().await {
        match_project_for_cwd(&cfg.cwd, &projects).map(|p| p.id)
    } else {
        None
    };

    let session_id = cfg
        .resume
        .as_ref()
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(new_session_id);
    let run_id = format!("run_{}", &Uuid::new_v4().simple().to_string()[..12]);

    let headers = ChatRequestHeaders {
        session_id: session_id.clone(),
        project_id: project_id.clone(),
        team_id: cfg.team_id.clone(),
        skills: cfg.skills.clone(),
        run_id: run_id.clone(),
        no_failover: cfg.no_failover,
    };

    let cancel = CancellationToken::new();

    // Optional --yes background auto-approver for tool calls in trusted automation
    let approver_handle = if cfg.auto_approve {
        let c = client.clone();
        let tok = cancel.clone();
        let rid = run_id.clone();
        Some(tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tok.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_millis(400)) => {
                        if let Ok(approvals) = c.list_approvals().await {
                            for apr in approvals {
                                if apr.run_id.as_deref() == Some(rid.as_str()) || apr.run_id.is_none() {
                                    let _ = c.answer_approval(&apr.id, true).await;
                                }
                            }
                        }
                    }
                }
            }
        }))
    } else {
        None
    };

    let (tx, mut rx) = mpsc::unbounded_channel();
    let started = Instant::now();
    let stream_client = client.clone();
    let model = cfg.model.clone();
    let stream_cancel = cancel.clone();

    tokio::spawn(async move {
        stream_client
            .stream_chat(
                model,
                vec![WireMessage {
                    role: "user".to_string(),
                    content: prompt,
                }],
                headers,
                stream_cancel,
                tx,
            )
            .await;
    });

    let mut full_content = String::new();
    let mut full_reasoning = String::new();
    let mut resolved_model = cfg.model.clone();
    let mut usage = Usage::default();
    let mut stream_err: Option<String> = None;

    while let Some(chunk) = rx.recv().await {
        match chunk {
            StreamChunk::Delta(text) => {
                full_content.push_str(&text);
                if !cfg.json_output {
                    print!("{text}");
                    let _ = io::stdout().flush();
                }
            }
            StreamChunk::Reasoning(r) => {
                full_reasoning.push_str(&r);
            }
            StreamChunk::Model(m) => {
                resolved_model = m;
            }
            StreamChunk::Usage(u) => {
                usage = u;
            }
            StreamChunk::Done => break,
            StreamChunk::Cancelled => {
                stream_err = Some("Cancelled".to_string());
                break;
            }
            StreamChunk::Error(e) => {
                stream_err = Some(e);
                break;
            }
        }
    }

    cancel.cancel();
    if let Some(h) = approver_handle {
        let _ = h.await;
    }

    if let Some(err) = stream_err {
        if cfg.json_output {
            println!(
                "{}",
                json!({
                    "ok": false,
                    "error": err,
                    "session_id": session_id,
                    "project_id": project_id,
                    "model": resolved_model,
                })
            );
        } else {
            eprintln!("\neay-code error: {err}");
        }
        return 1;
    }

    if cfg.json_output {
        println!(
            "{}",
            json!({
                "ok": true,
                "model": resolved_model,
                "session_id": session_id,
                "project_id": project_id,
                "duration_ms": started.elapsed().as_millis() as u64,
                "usage": usage,
                "reasoning": full_reasoning,
                "content": full_content,
            })
        );
    } else if !full_content.ends_with('\n') {
        println!();
    }

    0
}
