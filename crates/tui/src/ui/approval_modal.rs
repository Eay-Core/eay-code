use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::ui::picker_modal::centered_rect;
use eay_code_core::gateway::types::ApprovalItem;

pub fn draw_approval_modal(frame: &mut Frame, area: Rect, approval: &ApprovalItem) {
    let modal = centered_rect(68, 42, area);
    frame.render_widget(Clear, modal);

    let countdown = approval.expires_at.map(|exp| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let rem = (exp - now).max(0.0).ceil() as u64;
        format!("expires in {rem}s")
    });

    let title = match countdown {
        Some(c) => format!(" Tool Approval Required ({c}) "),
        None => " Tool Approval Required ".to_string(),
    };

    let mut lines = vec![Line::from(vec![
        Span::styled("Tool:  ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            approval.tool.clone(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
    ])];

    if let Some(agent) = &approval.agent {
        lines.push(Line::from(vec![
            Span::styled("Agent: ", Style::default().fg(Color::DarkGray)),
            Span::styled(agent.clone(), Style::default().fg(Color::Cyan)),
        ]));
    }

    if let Some(summary) = &approval.summary {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            summary.clone(),
            Style::default().fg(Color::White),
        )));
    } else if let Some(args) = &approval.args {
        lines.push(Line::from(""));
        let pretty = serde_json::to_string_pretty(args).unwrap_or_else(|_| args.to_string());
        for l in pretty.lines().take(8) {
            lines.push(Line::from(Span::styled(
                l.to_string(),
                Style::default().fg(Color::Gray),
            )));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(
            " [Y / Enter] Approve ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("   "),
        Span::styled(
            " [N / Esc] Deny ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let widget = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .style(Style::default().bg(Color::Black)),
    );
    frame.render_widget(widget, modal);
}
