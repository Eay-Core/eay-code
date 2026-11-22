use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::gateway::types::GatewayEvent;
use crate::gateway::GatewayClient;

/// Subscribe to `/gateway/events` SSE with exponential backoff reconnect.
pub async fn subscribe_gateway_events(
    client: GatewayClient,
    cancel: CancellationToken,
    tx: mpsc::UnboundedSender<GatewayEvent>,
) {
    let mut backoff_ms = 500u64;

    loop {
        if cancel.is_cancelled() {
            return;
        }

        let req = client
            .http
            .get(client.url("/gateway/events"))
            .headers(client.admin_headers())
            .send();

        let resp = tokio::select! {
            _ = cancel.cancelled() => return,
            res = req => res,
        };

        let Ok(resp) = resp else {
            sleep_or_cancel(Duration::from_millis(backoff_ms), &cancel).await;
            backoff_ms = (backoff_ms * 2).min(8000);
            continue;
        };

        if !resp.status().is_success() {
            sleep_or_cancel(Duration::from_millis(backoff_ms), &cancel).await;
            backoff_ms = (backoff_ms * 2).min(8000);
            continue;
        }

        backoff_ms = 500;
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();

        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return,
                item = stream.next() => item,
            };

            let Some(Ok(bytes)) = chunk else {
                break;
            };

            buf.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(idx) = buf.find('\n') {
                let line = buf[..idx].trim_end_matches('\r').to_string();
                buf.drain(..=idx);
                let Some(payload) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = payload.trim();
                if data.is_empty() {
                    continue;
                }
                if let Ok(event) = serde_json::from_str::<GatewayEvent>(data) {
                    if tx.send(event).is_err() {
                        return;
                    }
                }
            }
        }

        sleep_or_cancel(Duration::from_millis(backoff_ms), &cancel).await;
        backoff_ms = (backoff_ms * 2).min(8000);
    }
}

async fn sleep_or_cancel(dur: Duration, cancel: &CancellationToken) {
    tokio::select! {
        _ = cancel.cancelled() => {}
        _ = tokio::time::sleep(dur) => {}
    }
}
