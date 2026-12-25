use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::state::DiffModalState;
use crate::ui::picker_modal::centered_rect;

pub fn draw_diff_modal(frame: &mut Frame, area: Rect, diff: &DiffModalState) {
    let modal = centered_rect(88, 80, area);
    frame.render_widget(Clear, modal);

    let lines: Vec<Line<'static>> = diff
        .content
        .lines()
        .map(|l| {
            let style = if l.starts_with("+++") || l.starts_with("---") || l.starts_with("diff ") {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else if l.starts_with("@@") {
                Style::default().fg(Color::Cyan)
            } else if l.starts_with('+') {
                Style::default().fg(Color::Green)
            } else if l.starts_with('-') {
                Style::default().fg(Color::Red)
            } else {
                Style::default().fg(Color::Gray)
            };
            Line::from(Span::styled(l.to_string(), style))
        })
        .collect();

    let widget = Paragraph::new(lines).scroll((diff.scroll, 0)).block(
        Block::default()
            .title(format!(" {} (↑/↓ scroll · Esc close) ", diff.title))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .style(Style::default().bg(Color::Black)),
    );
    frame.render_widget(widget, modal);
}
