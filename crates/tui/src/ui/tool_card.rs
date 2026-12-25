use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::app::state::ToolStep;

/// Render compact bordered Activity / Tool Call lines inside the transcript.
pub fn render_tool_card(tools: &[ToolStep], expanded: bool) -> Vec<Line<'static>> {
    if tools.is_empty() {
        return Vec::new();
    }

    let mut lines = Vec::new();
    let active_count = tools.iter().filter(|t| !t.done).count();
    let header_label = if active_count > 0 {
        format!("  ┌─ Activity ({} tools · running) ", tools.len())
    } else {
        format!("  ┌─ Activity ({} tools) ", tools.len())
    };

    lines.push(Line::from(Span::styled(
        header_label,
        Style::default().fg(Color::DarkGray),
    )));

    let visible: &[ToolStep] = if expanded || tools.len() <= 5 {
        tools
    } else {
        &tools[tools.len() - 5..]
    };

    if !expanded && tools.len() > 5 {
        lines.push(Line::from(Span::styled(
            format!("  │ … {} earlier steps (Ctrl+O to expand)", tools.len() - 5),
            Style::default().fg(Color::DarkGray),
        )));
    }

    for step in visible {
        let (glyph, color) = if step.done {
            ("✓", Color::Green)
        } else {
            ("▸", Color::Cyan)
        };
        let mut spans = vec![
            Span::styled("  │ ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{glyph} "),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:<14}", step.tool),
                Style::default().fg(Color::White),
            ),
        ];
        if !step.detail.is_empty() {
            let clean = step.detail.lines().next().unwrap_or("");
            spans.push(Span::styled(
                format!(" {clean}"),
                Style::default().fg(Color::Gray),
            ));
        }
        if let Some(ms) = step.duration_ms {
            spans.push(Span::styled(
                format!("  {ms}ms"),
                Style::default().fg(Color::DarkGray),
            ));
        }
        lines.push(Line::from(spans));
    }

    lines.push(Line::from(Span::styled(
        "  └────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines
}
