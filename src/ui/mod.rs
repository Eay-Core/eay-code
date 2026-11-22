pub mod approval_modal;
pub mod diff_view;
pub mod markdown;
pub mod picker_modal;
pub mod tool_card;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::commands::matching_commands;
use crate::app::state::{ActiveModal, AppState, MessageRole};
use crate::ui::approval_modal::draw_approval_modal;
use crate::ui::diff_view::draw_diff_modal;
use crate::ui::markdown::render_markdown;
use crate::ui::picker_modal::draw_picker_modal;
use crate::ui::tool_card::render_tool_card;

pub fn draw(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    let slash_hints = if state.input.trim_start().starts_with('/') {
        matching_commands(&state.input)
    } else {
        Vec::new()
    };
    let hint_height = if slash_hints.is_empty() {
        0
    } else {
        (slash_hints.len().min(5) as u16) + 2
    };
    let input_lines = state.input.lines().count().clamp(1, 5) as u16;
    let composer_height = input_lines + 3;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(hint_height),
            Constraint::Length(composer_height),
        ])
        .split(area);

    draw_header(frame, chunks[0], state);
    draw_transcript(frame, chunks[1], state);
    if hint_height > 0 {
        draw_slash_hints(frame, chunks[2], &slash_hints);
    }
    draw_composer(frame, chunks[3], state);

    match &state.modal {
        ActiveModal::None => {}
        ActiveModal::Picker(picker) => draw_picker_modal(frame, area, picker),
        ActiveModal::Approval(apr) => draw_approval_modal(frame, area, apr),
        ActiveModal::Diff(diff) => draw_diff_modal(frame, area, diff),
    }
}

fn draw_header(frame: &mut Frame, area: Rect, state: &AppState) {
    let proj_label = match (&state.project, &state.git_branch) {
        (Some(p), Some(br)) => format!("{} ({br})", p.name),
        (Some(p), None) => p.name.clone(),
        (None, Some(br)) => format!("{} ({br}) [unbound]", state.cwd_display),
        (None, None) => format!("{} [unbound]", state.cwd_display),
    };

    let (gw_dot, gw_color, gw_text) = if state.gateway_ok {
        let ver = if state.gateway_version.is_empty() {
            "ok".to_string()
        } else {
            format!("v{} ok", state.gateway_version)
        };
        ("●", Color::Green, ver)
    } else {
        ("○", Color::Red, "offline".to_string())
    };

    let mut spans = vec![
        Span::styled(
            " eay-code ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("  {proj_label}"), Style::default().fg(Color::White)),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(state.model.clone(), Style::default().fg(Color::LightCyan)),
    ];

    if let Some(team) = &state.team_id {
        spans.push(Span::styled(
            format!("  team:{team}"),
            Style::default().fg(Color::Magenta),
        ));
    }

    if state.total_tokens() > 0 {
        spans.push(Span::styled(
            format!("  ·  {} tok", format_tokens(state.total_tokens())),
            Style::default().fg(Color::DarkGray),
        ));
    }

    spans.push(Span::styled(
        "  ·  gw ",
        Style::default().fg(Color::DarkGray),
    ));
    spans.push(Span::styled(gw_dot, Style::default().fg(gw_color)));
    spans.push(Span::styled(
        format!(" {gw_text} "),
        Style::default().fg(gw_color),
    ));

    let bar = Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Rgb(20, 22, 28)));
    frame.render_widget(bar, area);
}

fn draw_transcript(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut lines: Vec<Line<'static>> = Vec::new();

    if state.messages.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(
                "  eay-code",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " — Multi-provider terminal coding agent powered by eay-gateway",
                Style::default().fg(Color::Gray),
            ),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Tips: type a task to start · /model to switch models · /agent · /skill · /diff · Ctrl+K commands",
            Style::default().fg(Color::DarkGray),
        )));
        if !state.gateway_ok {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!(
                    "  ⚠ Gateway unreachable at {} — start eay-gateway or pass --gateway <url>",
                    state.gateway_url
                ),
                Style::default().fg(Color::Yellow),
            )));
        }
        if state.project.is_none() && state.gateway_ok {
            lines.push(Line::from(Span::styled(
                "  ℹ Folder not yet registered as a gateway project — run /project bind to enable file & shell tools.",
                Style::default().fg(Color::DarkGray),
            )));
        }
    } else {
        for (idx, msg) in state.messages.iter().enumerate() {
            let is_last = idx + 1 == state.messages.len();
            match msg.role {
                MessageRole::User => {
                    lines.push(Line::from(""));
                    lines.push(Line::from(vec![
                        Span::styled(
                            "  you › ",
                            Style::default()
                                .fg(Color::LightCyan)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            msg.content.lines().next().unwrap_or("").to_string(),
                            Style::default().fg(Color::White),
                        ),
                    ]));
                    for extra in msg.content.lines().skip(1) {
                        lines.push(Line::from(Span::styled(
                            format!("        {extra}"),
                            Style::default().fg(Color::White),
                        )));
                    }
                }
                MessageRole::Assistant => {
                    lines.push(Line::from(""));
                    let mut meta = vec![Span::styled(
                        format!("  {}", msg.model.as_deref().unwrap_or("assistant")),
                        Style::default()
                            .fg(Color::Green)
                            .add_modifier(Modifier::BOLD),
                    )];
                    if let Some(ms) = msg.duration_ms {
                        meta.push(Span::styled(
                            format!(" · {:.1}s", ms as f64 / 1000.0),
                            Style::default().fg(Color::DarkGray),
                        ));
                    } else if is_last && state.streaming {
                        meta.push(Span::styled(
                            " · streaming…",
                            Style::default().fg(Color::Cyan),
                        ));
                    }
                    if let Some(tok) = msg.tokens {
                        meta.push(Span::styled(
                            format!(" · {} tok", format_tokens(tok)),
                            Style::default().fg(Color::DarkGray),
                        ));
                    }
                    lines.push(Line::from(meta));

                    if !msg.tools.is_empty() {
                        lines.extend(render_tool_card(&msg.tools, state.show_details));
                    }

                    if !msg.reasoning.is_empty() {
                        if state.show_details {
                            lines.push(Line::from(Span::styled(
                                "  [reasoning]",
                                Style::default().fg(Color::DarkGray),
                            )));
                            for rl in msg.reasoning.lines() {
                                lines.push(Line::from(Span::styled(
                                    format!("  │ {rl}"),
                                    Style::default().fg(Color::DarkGray),
                                )));
                            }
                        } else {
                            lines.push(Line::from(Span::styled(
                                format!(
                                    "  ▸ Reasoning ({} chars — Ctrl+O to toggle)",
                                    msg.reasoning.len()
                                ),
                                Style::default().fg(Color::DarkGray),
                            )));
                        }
                    }

                    if !msg.content.is_empty() {
                        lines.extend(render_markdown(&msg.content));
                    } else if is_last && state.streaming {
                        lines.push(Line::from(Span::styled(
                            "  Thinking…",
                            Style::default().fg(Color::DarkGray),
                        )));
                    }
                }
                MessageRole::System => {
                    lines.push(Line::from(""));
                    for l in msg.content.lines() {
                        lines.push(Line::from(Span::styled(
                            format!("  ℹ {l}"),
                            Style::default().fg(Color::Yellow),
                        )));
                    }
                }
            }
        }
    }

    lines.push(Line::from(""));

    let inner_height = area.height.saturating_sub(1);
    let inner_width = area.width.saturating_sub(2).max(1) as usize;
    let total_wrapped: u16 = lines
        .iter()
        .map(|l| {
            let w = l.width();
            if w == 0 {
                1
            } else {
                w.div_ceil(inner_width) as u16
            }
        })
        .sum();

    let max_scroll = total_wrapped.saturating_sub(inner_height);
    let scroll_y = if state.auto_follow {
        max_scroll
    } else {
        max_scroll.saturating_sub(state.scroll_from_bottom)
    };

    let transcript = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(transcript, area);
}

fn draw_slash_hints(
    frame: &mut Frame,
    area: Rect,
    specs: &[&'static crate::app::commands::CommandSpec],
) {
    let lines: Vec<Line<'static>> = specs
        .iter()
        .take(5)
        .map(|s| {
            Line::from(vec![
                Span::styled(
                    format!("  {:<18}", s.usage),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(s.description, Style::default().fg(Color::Gray)),
            ])
        })
        .collect();

    let block = Block::default()
        .title(" Commands ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn draw_composer(frame: &mut Frame, area: Rect, state: &AppState) {
    let skills_label = if state.skills.is_empty() {
        "none".to_string()
    } else {
        state
            .skills
            .iter()
            .map(|s| {
                if s == "*" {
                    "*".to_string()
                } else {
                    format!("+{s}")
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };

    let status_right = if let Some(notice) = &state.status_notice {
        notice.clone()
    } else if state.streaming {
        "Esc cancel · Ctrl+O details".to_string()
    } else {
        "Enter send · Ctrl+M model · Ctrl+K commands · /quit".to_string()
    };

    let title_bottom = format!(
        " Skills: {skills_label} · Session: {} · {status_right} ",
        state.session_id
    );

    let border_color = if state.streaming {
        Color::Yellow
    } else {
        Color::Cyan
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title_bottom(Line::from(Span::styled(
            title_bottom,
            Style::default().fg(Color::DarkGray),
        )));

    let prompt_display = if state.input.is_empty() {
        Line::from(vec![
            Span::styled("› ", Style::default().fg(Color::Cyan)),
            Span::styled(
                "Ask eay-code to inspect, edit, or run commands… (/ for commands)",
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        let before = &state.input[..state.cursor_byte.min(state.input.len())];
        let after = &state.input[state.cursor_byte.min(state.input.len())..];
        Line::from(vec![
            Span::styled("› ", Style::default().fg(Color::Cyan)),
            Span::styled(before.to_string(), Style::default().fg(Color::White)),
            Span::styled("▏", Style::default().fg(Color::Cyan)),
            Span::styled(after.to_string(), Style::default().fg(Color::White)),
        ])
    };

    let composer = Paragraph::new(prompt_display)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(composer, area);
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
