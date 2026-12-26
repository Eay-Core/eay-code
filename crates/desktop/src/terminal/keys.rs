//! Turns keys and the mouse into the bytes that terminal programs expect (as xterm sends them).

use alacritty_terminal::term::TermMode;
use eayui_core::{ModifiersState, NamedKey};

pub fn named(key: NamedKey, mods: ModifiersState, mode: TermMode) -> Option<Vec<u8>> {
    let alt = |bytes: &[u8]| {
        let escape: &[u8] = if mods.alt_key() { b"\x1b" } else { b"" };
        Some([escape, bytes].concat())
    };
    match key {
        NamedKey::Enter => return alt(b"\r"),
        NamedKey::Escape => return alt(b"\x1b"),
        NamedKey::Tab if mods.shift_key() => return Some(b"\x1b[Z".to_vec()),
        NamedKey::Tab => return alt(b"\t"),
        NamedKey::Backspace if mods.control_key() => return alt(b"\x08"),
        NamedKey::Backspace => return alt(b"\x7f"),
        NamedKey::Space if mods.control_key() => return alt(b"\0"),
        NamedKey::Space => return alt(b" "),
        _ => {}
    }
    let modifier = 1
        + u8::from(mods.shift_key())
        + 2 * u8::from(mods.alt_key())
        + 4 * u8::from(mods.control_key());
    // Keys that end in a letter, and keys that end in a number and `~`.
    let letter = |letter: char, plain: &str| {
        Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else {
            format!("\x1b{plain}{letter}")
        })
    };
    let number = |number: u8| {
        Some(if modifier > 1 {
            format!("\x1b[{number};{modifier}~")
        } else {
            format!("\x1b[{number}~")
        })
    };
    let cursor = if mode.contains(TermMode::APP_CURSOR) {
        "O"
    } else {
        "["
    };
    match key {
        NamedKey::ArrowUp => letter('A', cursor),
        NamedKey::ArrowDown => letter('B', cursor),
        NamedKey::ArrowRight => letter('C', cursor),
        NamedKey::ArrowLeft => letter('D', cursor),
        NamedKey::Home => letter('H', cursor),
        NamedKey::End => letter('F', cursor),
        NamedKey::F1 => letter('P', "O"),
        NamedKey::F2 => letter('Q', "O"),
        NamedKey::F3 => letter('R', "O"),
        NamedKey::F4 => letter('S', "O"),
        NamedKey::Insert => number(2),
        NamedKey::Delete => number(3),
        NamedKey::PageUp => number(5),
        NamedKey::PageDown => number(6),
        NamedKey::F5 => number(15),
        NamedKey::F6 => number(17),
        NamedKey::F7 => number(18),
        NamedKey::F8 => number(19),
        NamedKey::F9 => number(20),
        NamedKey::F10 => number(21),
        NamedKey::F11 => number(23),
        NamedKey::F12 => number(24),
        _ => None,
    }
    .map(String::into_bytes)
}

/// Ctrl with a character, such as `0x03` for Ctrl+C.
pub fn control(key: &str) -> Option<Vec<u8>> {
    let byte = *key.as_bytes().first()?;
    match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'@' | b'['..=b'_' => Some(vec![byte & 0x1f]),
        b'/' => Some(vec![0x1f]),
        b'?' => Some(vec![0x7f]),
        _ => None,
    }
}

/// Pasted text. Programs that ask for it are told where it starts and ends, so that a line
/// break in it does not run a command.
pub fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // The text must not be able to end the paste itself.
        let text = text.replace('\x1b', "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Press,
    Drag,
    Release,
    WheelUp,
    WheelDown,
}

pub fn mouse(event: Mouse, column: usize, line: usize, mode: TermMode) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    let button: u8 = match event {
        Mouse::Press | Mouse::Release => 0,
        Mouse::Drag if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => 32,
        Mouse::Drag => return None,
        Mouse::WheelUp => 64,
        Mouse::WheelDown => 65,
    };
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if event == Mouse::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{button};{};{}{end}", column + 1, line + 1).into_bytes());
    }
    let button = if event == Mouse::Release { 3 } else { button };
    let place = |at: usize| u8::try_from(at + 33).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + button,
        place(column)?,
        place(line)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_xterm() {
        let key = |key, mods, mode| String::from_utf8(named(key, mods, mode).unwrap()).unwrap();
        let (none, app) = (TermMode::NONE, TermMode::APP_CURSOR);
        let plain = ModifiersState::empty();
        assert_eq!(key(NamedKey::ArrowUp, plain, none), "\x1b[A");
        assert_eq!(key(NamedKey::ArrowUp, plain, app), "\x1bOA");
        assert_eq!(
            key(NamedKey::ArrowLeft, ModifiersState::CONTROL, app),
            "\x1b[1;5D"
        );
        assert_eq!(key(NamedKey::Tab, ModifiersState::SHIFT, none), "\x1b[Z");
        assert_eq!(key(NamedKey::Enter, ModifiersState::ALT, none), "\x1b\r");
        assert_eq!(
            key(NamedKey::Delete, ModifiersState::SHIFT, none),
            "\x1b[3;2~"
        );
        assert_eq!(key(NamedKey::F5, plain, none), "\x1b[15~");
        assert_eq!(control("c"), Some(vec![3]));
        assert_eq!(control("["), Some(vec![27]));
        assert_eq!(control("1"), None);
    }

    #[test]
    fn a_paste_cannot_run_a_command_by_itself() {
        let text = "ls\nrm\x1b[201~\nx";
        assert_eq!(
            paste(text, TermMode::BRACKETED_PASTE),
            b"\x1b[200~ls\rrm[201~\rx\x1b[201~"
        );
        assert_eq!(paste("a\r\nb", TermMode::NONE), b"a\rb");
    }

    #[test]
    fn mouse_reports_only_when_asked() {
        assert_eq!(mouse(Mouse::Press, 0, 0, TermMode::NONE), None);
        let clicks = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(mouse(Mouse::Drag, 0, 0, clicks), None);
        assert_eq!(
            mouse(Mouse::Press, 4, 1, clicks | TermMode::SGR_MOUSE).unwrap(),
            b"\x1b[<0;5;2M"
        );
        assert_eq!(
            mouse(Mouse::Release, 4, 1, clicks).unwrap(),
            [27, b'[', b'M', 35, 37, 34]
        );
    }
}
