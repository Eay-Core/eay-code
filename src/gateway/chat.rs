use futures_util::StreamExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::gateway::types::{
    ChatCompletionRequest, ChatRequestHeaders, StreamOptions, Usage, WireMessage,
};
use crate::gateway::GatewayClient;

#[derive(Debug, Clone)]
pub enum StreamChunk {
    Delta(String),
    Reasoning(String),
    Model(String),
    Usage(Usage),
    Done,
    Cancelled,
    Error(String),
}

impl GatewayClient {
    pub async fn stream_chat(
        &self,
        model: String,
        messages: Vec<WireMessage>,
        headers_opts: ChatRequestHeaders,
        cancel: CancellationToken,
        tx: mpsc::UnboundedSender<StreamChunk>,
    ) {
        let body = ChatCompletionRequest {
            model,
            messages,
            stream: true,
            stream_options: Some(StreamOptions {
                include_usage: true,
            }),
        };

        let request_fut = self
            .http
            .post(self.url("/v1/chat/completions"))
            .headers(self.chat_headers(&headers_opts))
            .json(&body)
            .send();

        let resp = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = tx.send(StreamChunk::Cancelled);
                return;
            }
            res = request_fut => match res {
                Ok(r) => r,
                Err(err) => {
                    let _ = tx.send(StreamChunk::Error(format!("Connection failed: {err}")));
                    return;
                }
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            let msg = extract_error_message(&text).unwrap_or_else(|| {
                if text.trim().is_empty() {
                    format!("Gateway returned HTTP {status}")
                } else {
                    format!("HTTP {status}: {}", text.trim())
                }
            });
            let _ = tx.send(StreamChunk::Error(msg));
            return;
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let mut reported_model = false;

        loop {
            let next_chunk = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = tx.send(StreamChunk::Cancelled);
                    return;
                }
                item = stream.next() => item,
            };

            let Some(chunk_res) = next_chunk else {
                break;
            };

            let bytes = match chunk_res {
                Ok(b) => b,
                Err(err) => {
                    let _ = tx.send(StreamChunk::Error(format!("Stream interrupted: {err}")));
                    return;
                }
            };

            buffer.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(newline_idx) = buffer.find('\n') {
                let line = buffer[..newline_idx].trim_end_matches('\r').to_string();
                buffer.drain(..=newline_idx);

                let Some(payload) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = payload.trim();
                if data.is_empty() {
                    continue;
                }
                if data == "[DONE]" {
                    let _ = tx.send(StreamChunk::Done);
                    return;
                }

                if let Ok(val) = serde_json::from_str::<Value>(data) {
                    if let Some(err_msg) = val.get("error").and_then(|e| {
                        e.get("message")
                            .and_then(Value::as_str)
                            .or_else(|| e.as_str())
                    }) {
                        let _ = tx.send(StreamChunk::Error(err_msg.to_string()));
                        return;
                    }

                    if !reported_model {
                        if let Some(m) = val.get("model").and_then(Value::as_str) {
                            if !m.is_empty() {
                                reported_model = true;
                                let _ = tx.send(StreamChunk::Model(m.to_string()));
                            }
                        }
                    }

                    if let Some(usage_val) = val.get("usage") {
                        if let Ok(usage) = serde_json::from_value::<Usage>(usage_val.clone()) {
                            if usage.total_tokens > 0
                                || usage.prompt_tokens > 0
                                || usage.completion_tokens > 0
                            {
                                let _ = tx.send(StreamChunk::Usage(usage));
                            }
                        }
                    }

                    if let Some(delta) = val
                        .get("choices")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(|c| c.get("delta"))
                    {
                        if let Some(r) = delta
                            .get("reasoning_content")
                            .or_else(|| delta.get("reasoning"))
                            .and_then(Value::as_str)
                        {
                            if !r.is_empty() {
                                let _ = tx.send(StreamChunk::Reasoning(r.to_string()));
                            }
                        }
                        if let Some(c) = delta.get("content").and_then(Value::as_str) {
                            if !c.is_empty() {
                                let _ = tx.send(StreamChunk::Delta(c.to_string()));
                            }
                        }
                    }
                }
            }
        }

        let _ = tx.send(StreamChunk::Done);
    }
}

fn extract_error_message(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    val.get("error")
        .and_then(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str())
        })
        .or_else(|| val.get("message").and_then(Value::as_str))
        .map(|s| s.to_string())
}
