//! Everything the user can do in the window, with its name and shortcut. The command palette
//! lists all of it, which keeps every action within reach of the keyboard.

use eayui_core::{is_primary_modifier, ModifiersState};

use crate::store::ThemeChoice;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Files,
    Agents,
    Terminal,
}

impl Panel {
    pub const ALL: [Self; 3] = [Self::Files, Self::Agents, Self::Terminal];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    QuickOpen,
    Palette,
    OpenFolder,
    OpenRecent,
    NewFile,
    NewFolder,
    Rename,
    Delete,
    Refresh,
    CloseTab,
    NextTab,
    PreviousTab,
    FocusFiles,
    FocusEditor,
    Toggle(Panel),
    Grow(Panel),
    Shrink(Panel),
    ResetPanels,
    Theme(ThemeChoice),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    None,
    /// A key without modifiers, handled only while the file tree has the focus.
    Tree(&'static str),
    /// Ctrl, or Cmd on macOS, with a letter.
    Ctrl(&'static str),
    CtrlShift(&'static str),
}

use Command as C;
use Panel as P;

pub const ALL: &[(Command, &str, Keys)] = &[
    (C::QuickOpen, "Go to file", Keys::Ctrl("p")),
    (C::Palette, "Show all commands", Keys::CtrlShift("p")),
    (C::OpenFolder, "Open folder", Keys::Ctrl("o")),
    (C::OpenRecent, "Open recent folder", Keys::CtrlShift("o")),
    (C::NewFile, "New file", Keys::Ctrl("n")),
    (C::NewFolder, "New folder", Keys::CtrlShift("n")),
    (C::Rename, "Rename", Keys::Tree("F2")),
    (C::Delete, "Move to trash", Keys::Tree("Delete")),
    (C::Refresh, "Refresh files", Keys::Ctrl("r")),
    (C::CloseTab, "Close tab", Keys::Ctrl("w")),
    (C::NextTab, "Next tab", Keys::None),
    (C::PreviousTab, "Previous tab", Keys::None),
    (C::FocusFiles, "Go to file tree", Keys::CtrlShift("e")),
    (C::FocusEditor, "Go to open file", Keys::Ctrl("e")),
    (C::Toggle(P::Files), "Show or hide files", Keys::Ctrl("b")),
    (
        C::Toggle(P::Agents),
        "Show or hide agents",
        Keys::CtrlShift("b"),
    ),
    (
        C::Toggle(P::Terminal),
        "Show or hide terminal",
        Keys::Ctrl("j"),
    ),
    (C::Grow(P::Files), "Make files wider", Keys::None),
    (C::Shrink(P::Files), "Make files narrower", Keys::None),
    (C::Grow(P::Agents), "Make agents wider", Keys::None),
    (C::Shrink(P::Agents), "Make agents narrower", Keys::None),
    (C::Grow(P::Terminal), "Make terminal taller", Keys::None),
    (C::Shrink(P::Terminal), "Make terminal shorter", Keys::None),
    (C::ResetPanels, "Reset panel sizes", Keys::None),
    (
        C::Theme(ThemeChoice::System),
        "Theme: same as system",
        Keys::None,
    ),
    (C::Theme(ThemeChoice::Dark), "Theme: dark", Keys::None),
    (C::Theme(ThemeChoice::Light), "Theme: light", Keys::None),
];

impl Keys {
    pub fn label(self) -> Option<String> {
        let (ctrl, shift) = if cfg!(target_os = "macos") {
            ("⌘", "⇧")
        } else {
            ("Ctrl+", "Shift+")
        };
        match self {
            Self::None => None,
            Self::Tree(key) => Some(key.to_string()),
            Self::Ctrl(key) => Some(format!("{ctrl}{}", key.to_uppercase())),
            Self::CtrlShift(key) => Some(format!("{ctrl}{shift}{}", key.to_uppercase())),
        }
    }
}

pub fn shortcut(command: Command) -> Option<String> {
    let (.., keys) = ALL.iter().find(|(c, ..)| *c == command)?;
    keys.label()
}

/// The command for a letter pressed with `modifiers`.
pub fn for_key(key: &str, modifiers: ModifiersState) -> Option<Command> {
    // AltGr counts as Ctrl+Alt on Windows and types characters on many keyboards.
    if !is_primary_modifier(modifiers) || modifiers.alt_key() {
        return None;
    }
    let shift = modifiers.shift_key();
    ALL.iter()
        .find(|(.., keys)| match keys {
            Keys::Ctrl(letter) => !shift && *letter == key,
            Keys::CtrlShift(letter) => shift && *letter == key,
            _ => false,
        })
        .map(|(command, ..)| *command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_commands_share_a_name_or_shortcut() {
        for (i, (command, name, keys)) in ALL.iter().enumerate() {
            for (other, other_name, other_keys) in &ALL[i + 1..] {
                assert_ne!(command, other);
                assert_ne!(name, other_name);
                assert!(
                    *keys == Keys::None || keys != other_keys,
                    "{name} and {other_name}"
                );
            }
        }
    }
}
