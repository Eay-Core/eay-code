use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph};
use ratatui::Frame;

use crate::app::state::PickerState;

pub fn draw_picker_modal(frame: &mut Frame, area: Rect, picker: &PickerState) {
    let modal = centered_rect(72, 65, area);
    frame.render_widget(Clear, modal);

    let block = Block::default()
        .title(format!(" {} ", picker.title))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .style(Style::default().bg(Color::Black));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(inner);

    let search = Paragraph::new(Line::from(vec![
        Span::styled("Filter › ", Style::default().fg(Color::Cyan)),
        Span::styled(picker.query.clone(), Style::default().fg(Color::White)),
        Span::styled("▏", Style::default().fg(Color::Cyan)),
    ]))
    .block(
        Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(search, chunks[0]);

    let filtered = picker.filtered();
    let selected = picker.selected.min(filtered.len().saturating_sub(1));
    let items: Vec<ListItem> = if filtered.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "  No matches.",
            Style::default().fg(Color::DarkGray),
        )))]
    } else {
        filtered
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let is_sel = i == selected;
                let marker = if entry.active { "● " } else { "  " };
                let prefix = if is_sel { "▸ " } else { "  " };
                let label_style = if is_sel {
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else if entry.active {
                    Style::default()
                        .fg(Color::LightGreen)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };
                let detail_style = if is_sel {
                    Style::default().fg(Color::Black).bg(Color::Cyan)
                } else {
                    Style::default().fg(Color::DarkGray)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{prefix}{marker}{}", entry.label), label_style),
                    Span::styled(
                        if entry.detail.is_empty() {
                            String::new()
                        } else {
                            format!("  {}", entry.detail)
                        },
                        detail_style,
                    ),
                ]))
            })
            .collect()
    };

    frame.render_widget(List::new(items), chunks[1]);

    let footer = Paragraph::new(Line::from(Span::styled(
        " ↑/↓ navigate · Enter select · Esc close ",
        Style::default().fg(Color::DarkGray),
    )));
    frame.render_widget(footer, chunks[2]);
}

pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}
