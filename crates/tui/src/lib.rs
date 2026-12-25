//! The terminal app of eay-code.

mod actions;
mod app;
mod events;
mod input;
mod ui;

use std::io;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{DisableMouseCapture, EnableMouseCapture, EventStream};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use eay_code_core::config::RuntimeConfig;
use eay_code_core::gateway::events::subscribe_gateway_events;
use eay_code_core::gateway::projects::detect_git_branch;
use eay_code_core::gateway::GatewayClient;

use crate::app::state::AppState;
use crate::events::{handle_app_event, spawn_bootstrap, spawn_load_session, AppEvent};
use crate::input::handle_terminal_event;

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

/// Runs the terminal app until the user quits.
pub async fn run(cfg: RuntimeConfig, client: GatewayClient) -> Result<()> {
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
