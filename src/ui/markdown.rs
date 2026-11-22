use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Convert Markdown text into styled `ratatui` lines.
/// Supports headings, fenced code blocks, bullet/numbered lists, bold, inline code, and rules.
pub fn render_markdown(md: &str) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut in_code_block = false;

    for raw_line in md.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            if !in_code_block {
                in_code_block = true;
                let lang = trimmed.trim_start_matches('`').trim();
                let label = if lang.is_empty() {
                    "── code ──".to_string()
                } else {
                    format!("── {lang} ──")
                };
                lines.push(Line::from(Span::styled(
                    format!("  {label}"),
                    Style::default().fg(Color::DarkGray),
                )));
            } else {
                in_code_block = false;
                lines.push(Line::from(Span::styled(
                    "  ──────────",
                    Style::default().fg(Color::DarkGray),
                )));
            }
            continue;
        }

        if in_code_block {
            lines.push(Line::from(Span::styled(
                format!("  │ {raw_line}"),
                Style::default().fg(Color::Cyan),
            )));
            continue;
        }

        if trimmed == "---" || trimmed == "***" {
            lines.push(Line::from(Span::styled(
                "  ────────────────────────────────────────",
                Style::default().fg(Color::DarkGray),
            )));
            continue;
        }

        if let Some(h) = trimmed.strip_prefix("### ") {
            lines.push(Line::from(Span::styled(
                format!("  {h}"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            lines.push(Line::from(Span::styled(
                format!("  {h}"),
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            lines.push(Line::from(Span::styled(
                format!("  {h}"),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            )));
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = raw_line.len().saturating_sub(trimmed.len());
            let pad = " ".repeat(2 + indent);
            let mut spans = vec![Span::styled(
                format!("{pad}• "),
                Style::default().fg(Color::Cyan),
            )];
            spans.extend(parse_inline(item));
            lines.push(Line::from(spans));
            continue;
        }

        if trimmed.is_empty() {
            lines.push(Line::from(""));
            continue;
        }

        let mut spans = vec![Span::raw("  ")];
        spans.extend(parse_inline(raw_line));
        lines.push(Line::from(spans));
    }

    lines
}

fn parse_inline(text: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = text;

    while !rest.is_empty() {
        let next_code = rest.find('`');
        let next_bold = rest.find("**");

        match (next_code, next_bold) {
            (Some(ci), Some(bi)) if ci < bi => {
                if ci > 0 {
                    spans.push(Span::raw(rest[..ci].to_string()));
                }
                let after = &rest[ci + 1..];
                if let Some(end) = after.find('`') {
                    spans.push(Span::styled(
                        after[..end].to_string(),
                        Style::default().fg(Color::LightGreen),
                    ));
                    rest = &after[end + 1..];
                } else {
                    spans.push(Span::raw(rest[ci..].to_string()));
                    break;
                }
            }
            (_, Some(bi)) => {
                if bi > 0 {
                    spans.push(Span::raw(rest[..bi].to_string()));
                }
                let after = &rest[bi + 2..];
                if let Some(end) = after.find("**") {
                    spans.push(Span::styled(
                        after[..end].to_string(),
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ));
                    rest = &after[end + 2..];
                } else {
                    spans.push(Span::raw(rest[bi..].to_string()));
                    break;
                }
            }
            (Some(ci), None) => {
                if ci > 0 {
                    spans.push(Span::raw(rest[..ci].to_string()));
                }
                let after = &rest[ci + 1..];
                if let Some(end) = after.find('`') {
                    spans.push(Span::styled(
                        after[..end].to_string(),
                        Style::default().fg(Color::LightGreen),
                    ));
                    rest = &after[end + 1..];
                } else {
                    spans.push(Span::raw(rest[ci..].to_string()));
                    break;
                }
            }
            (None, None) => {
                spans.push(Span::raw(rest.to_string()));
                break;
            }
        }
    }

    spans
}
