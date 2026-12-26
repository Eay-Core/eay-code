//! A copy of what a terminal shows, cut into pieces that are cheap to draw.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{color::Colors, point_to_viewport, Term};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use eayui_core::{EayTheme, Rgba};

const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    Rgba::rgba8(r, g, b, 255)
}

/// Cells next to each other with the same looks.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub column: usize,
    pub width: usize,
    pub text: String,
    pub color: Rgba,
    pub underline: bool,
    pub strikeout: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub runs: Vec<Run>,
    /// First column, width and colour of cells with their own background.
    pub backs: Vec<(usize, usize, Rgba)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub row: usize,
    pub columns: std::ops::Range<usize>,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub width: usize,
    pub shape: CursorShape,
}

#[derive(Debug, Clone, Default)]
pub struct Screen {
    pub rows: Vec<Row>,
    pub links: Vec<Link>,
    pub cursor: Option<Cursor>,
}

/// The colours a terminal starts with. Programs can change them.
#[derive(Debug, Clone)]
pub struct Palette {
    ansi: [Rgba; 16],
    pub text: Rgba,
    pub back: Rgba,
    pub cursor: Rgba,
    pub selection: Rgba,
}

impl Palette {
    pub fn new(theme: &EayTheme, dark: bool) -> Self {
        let ansi = if dark {
            [
                0x2E3444, 0xE5716B, 0x5EC48E, 0xE0A458, 0x60A5FA, 0xA78BFA, 0x4FC1C9, 0xC7C4BC,
                0x6B7183, 0xF48D87, 0x7FDBA8, 0xF0C07E, 0x8ABDFB, 0xC2ADFB, 0x7FD8DE, 0xF1EFE9,
            ]
        } else {
            [
                0x141518, 0xB42318, 0x15803D, 0x92600A, 0x2563EB, 0x7C3AED, 0x0E7490, 0x5B5E69,
                0x686B78, 0xC2281D, 0x178A42, 0xA16B0B, 0x2F6BED, 0x8547EE, 0x107F9E, 0x141518,
            ]
        };
        let c = &theme.colors;
        Self {
            ansi: ansi.map(Rgba::hex),
            text: c.text,
            back: c.canvas,
            cursor: c.accent,
            selection: c.accent.with_alpha(0.35),
        }
    }

    /// The colour with this number: 0 to 255 as programs know them, then the special ones.
    pub fn indexed(&self, index: usize) -> Rgba {
        let level = |n: usize| if n == 0 { 0 } else { (55 + n * 40) as u8 };
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let n = index - 16;
                rgb8(level(n / 36), level(n / 6 % 6), level(n % 6))
            }
            232..=255 => {
                let gray = (8 + (index - 232) * 10) as u8;
                rgb8(gray, gray, gray)
            }
            i if i == NamedColor::Background as usize => self.back,
            i if i == NamedColor::Cursor as usize => self.cursor,
            i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
                self.ansi[i - NamedColor::DimBlack as usize].with_alpha(0.65)
            }
            _ => self.text,
        }
    }

    pub fn rgb(&self, index: usize) -> Rgb {
        let color = self.indexed(index);
        let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgb {
            r: byte(color.r),
            g: byte(color.g),
            b: byte(color.b),
        }
    }

    fn resolve(&self, color: Color, bold: bool, changed: &Colors) -> Rgba {
        let index = match color {
            Color::Spec(rgb) => return rgb8(rgb.r, rgb.g, rgb.b),
            Color::Indexed(index) => index as usize,
            // There is no bold font, so bold text gets the bright colour, as in many terminals.
            Color::Named(name) if bold => name.to_bright() as usize,
            Color::Named(name) => name as usize,
        };
        match changed[index] {
            Some(rgb) => rgb8(rgb.r, rgb.g, rgb.b),
            None => self.indexed(index),
        }
    }
}

impl Screen {
    pub fn of<T: EventListener>(term: &Term<T>, palette: &Palette, focused: bool) -> Self {
        let content = term.renderable_content();
        let offset = content.display_offset;
        let mut screen = Self::default();
        let cursor = point_to_viewport(offset, content.cursor.point)
            .filter(|_| content.cursor.shape != CursorShape::Hidden);
        let mut line = LogicalLine::default();
        for cell in content.display_iter {
            let Some(point) = point_to_viewport(offset, cell.point) else {
                continue;
            };
            let (row, column) = (point.line, point.column.0);
            if screen.rows.len() <= row {
                screen.rows.resize_with(row + 1, Row::default);
            }
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let width = if flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let mut front = palette.resolve(cell.fg, flags.contains(Flags::BOLD), content.colors);
            let mut back = palette.resolve(cell.bg, false, content.colors);
            let mut own_back = cell.bg != Color::Named(NamedColor::Background);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut front, &mut back);
                own_back = true;
            }
            if flags.contains(Flags::DIM) {
                front = front.with_alpha(0.6);
            }
            if content.selection.is_some_and(|s| s.contains(cell.point)) {
                back = palette.selection;
                own_back = true;
            }
            if cursor == Some(point) {
                let shape = match content.cursor.shape {
                    CursorShape::Block if !focused => CursorShape::HollowBlock,
                    shape => shape,
                };
                if shape == CursorShape::Block {
                    front = palette.back;
                }
                screen.cursor = Some(Cursor {
                    row,
                    column,
                    width,
                    shape,
                });
            }
            let target = &mut screen.rows[row];
            if own_back {
                match target.backs.last_mut() {
                    Some((start, len, color)) if *start + *len == column && *color == back => {
                        *len += width;
                    }
                    _ => target.backs.push((column, width, back)),
                }
            }
            let shown = if flags.contains(Flags::HIDDEN) || cell.c.is_control() {
                ' '
            } else {
                cell.c
            };
            line.push(row, column, shown);
            if let Some(link) = cell.hyperlink() {
                screen.links.push(Link {
                    row,
                    columns: column..column + width,
                    url: link.uri().to_string(),
                });
            }
            if column + width >= term.grid().columns() && !flags.contains(Flags::WRAPLINE) {
                line.finish(&mut screen.links);
            }
            let underline = flags.intersects(Flags::ALL_UNDERLINES);
            let strikeout = flags.contains(Flags::STRIKEOUT);
            if shown == ' ' && !underline && !strikeout {
                continue;
            }
            // Characters from other fonts may have another width, so each gets its own place.
            let in_font = width == 1 && is_in_mono_font(shown) && cell.zerowidth().is_none();
            if let Some(last) = target.runs.last_mut() {
                let same = last.color == front
                    && last.underline == underline
                    && last.strikeout == strikeout
                    && last.text.chars().next_back().is_some_and(is_in_mono_font);
                let gap = column - (last.column + last.width).min(column);
                if same && in_font && (gap == 0 || (gap < 8 && !underline && !strikeout)) {
                    last.text.extend(std::iter::repeat_n(' ', gap));
                    last.text.push(shown);
                    last.width += gap + 1;
                    continue;
                }
            }
            let mut text = shown.to_string();
            text.extend(cell.zerowidth().into_iter().flatten());
            target.runs.push(Run {
                column,
                width,
                text,
                color: front,
                underline,
                strikeout,
            });
        }
        line.finish(&mut screen.links);
        screen
    }

    pub fn link_at(&self, row: usize, column: usize) -> Option<&str> {
        self.links
            .iter()
            .find(|link| link.row == row && link.columns.contains(&column))
            .map(|link| link.url.as_str())
    }
}

/// JetBrains Mono has these, all with the width of one cell.
pub fn is_in_mono_font(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a1}'..='\u{17f}' | '\u{2500}'..='\u{259f}')
}

/// A line of text that may go on in the next row.
#[derive(Default)]
struct LogicalLine {
    text: String,
    /// Row and column of each byte of `text`.
    places: Vec<(usize, usize)>,
}

impl LogicalLine {
    fn push(&mut self, row: usize, column: usize, c: char) {
        self.text.push(c);
        self.places.resize(self.text.len(), (row, column));
    }

    fn finish(&mut self, links: &mut Vec<Link>) {
        let mut from = 0;
        while let Some(start) = find_url(&self.text, from) {
            let rest = &self.text[start..];
            let end = rest
                .find(|c: char| c.is_whitespace() || c.is_control() || "\"'<>`{}|\\^│".contains(c))
                .unwrap_or(rest.len());
            let mut url = rest[..end].trim_end_matches(['.', ',', ':', ';', '!', '?']);
            // `(see https://example.com)` ends before the bracket, a wiki link may contain one.
            while let Some(shorter) = url.strip_suffix([')', ']']) {
                let (open, close) = if url.ends_with(')') {
                    ('(', ')')
                } else {
                    ('[', ']')
                };
                if url.matches(open).count() >= url.matches(close).count() {
                    break;
                }
                url = shorter;
            }
            for &(row, column) in &self.places[start..start + url.len()] {
                match links.last_mut() {
                    Some(last)
                        if last.row == row && last.url == url && last.columns.end >= column =>
                    {
                        last.columns.end = last.columns.end.max(column + 1);
                    }
                    _ => links.push(Link {
                        row,
                        columns: column..column + 1,
                        url: url.to_string(),
                    }),
                }
            }
            from = start + end.max(1);
        }
        self.text.clear();
        self.places.clear();
    }
}

fn find_url(text: &str, from: usize) -> Option<usize> {
    let rest = text.get(from..)?;
    ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
        .map(|at| from + at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn show(columns: usize, output: &str) -> Screen {
        let size = TermSize::new(columns, 4);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, output.as_bytes());
        Screen::of(&term, &palette(), true)
    }

    fn palette() -> Palette {
        Palette::new(&EayTheme::dark(), true)
    }

    fn runs(row: &Row) -> Vec<(usize, &str)> {
        row.runs
            .iter()
            .map(|run| (run.column, run.text.as_str()))
            .collect()
    }

    #[test]
    fn text_with_the_same_looks_is_one_run() {
        let screen = show(40, "one two \x1b[31mred\x1b[0m\r\n\x1b[44m  \x1b[0mx");
        assert_eq!(runs(&screen.rows[0]), [(0, "one two"), (8, "red")]);
        assert_eq!(screen.rows[0].runs[1].color, palette().indexed(1));
        assert_eq!(screen.rows[1].backs, [(0, 2, palette().indexed(4))]);
        assert_eq!(runs(&screen.rows[1]), [(2, "x")]);
    }

    #[test]
    fn wide_characters_and_emoji_keep_their_cells() {
        let screen = show(20, "a日本b👍c e\u{301}");
        assert_eq!(
            runs(&screen.rows[0]),
            [
                (0, "a"),
                (1, "日"),
                (3, "本"),
                (5, "b"),
                (6, "👍"),
                (8, "c"),
                (10, "e\u{301}")
            ]
        );
        assert_eq!(screen.cursor.unwrap().column, 11);
    }

    #[test]
    fn links_are_found_across_rows_and_without_the_text_around_them() {
        let screen = show(20, "(see https://ab.example/x_(y)).\r\n");
        let url = "https://ab.example/x_(y)";
        assert_eq!(screen.link_at(0, 5), Some(url));
        assert_eq!(screen.link_at(0, 4), None);
        assert_eq!(screen.link_at(1, 8), Some(url));
        assert_eq!(screen.link_at(1, 9), None);
    }

    #[test]
    fn the_cursor_hides_when_the_program_asks() {
        assert_eq!(show(20, "\x1b[?25l").cursor, None);
        assert_eq!(show(20, "ab").cursor.unwrap().shape, CursorShape::Block);
    }
}
