//! Keyboard and mouse input.

use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use eay_code_core::config::RuntimeConfig;
use eay_code_core::gateway::GatewayClient;

use crate::actions::{apply_picker_selection, cancel_active_stream, open_picker, submit_input};
use crate::app::state::{ActiveModal, AppState, PickerKind};
use crate::events::AppEvent;

pub(crate) fn handle_terminal_event(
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
