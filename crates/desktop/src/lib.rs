//! The desktop app of eay-code. For now it is an empty window that shows the open folder.

use std::path::Path;

use eayui_components::ui;
use eayui_core::{run_app, EayApp, EayError, EayTheme, Message, NodeId, UiArena, WindowConfig};

#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    /// There is no screen to open a window on, for example over SSH.
    #[error("no display found")]
    NoDisplay,
    #[error(transparent)]
    Window(#[from] EayError),
}

/// Opens the main window for `folder`. Blocks until the user closes it, and must be called on
/// the main thread.
pub fn run(folder: &Path) -> Result<(), DesktopError> {
    if !has_display() {
        return Err(DesktopError::NoDisplay);
    }
    run_app(DesktopApp::new(folder))?;
    Ok(())
}

/// Linux and the BSDs name their display in the environment. Windows and macOS have no such
/// check, so there a missing display only shows as an error from [`run_app`].
#[cfg(all(unix, not(target_os = "macos")))]
fn has_display() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn has_display() -> bool {
    true
}

/// The window cannot send any message yet.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Msg {}

impl Message for Msg {}

struct DesktopApp {
    title: String,
    folder: String,
    theme: EayTheme,
}

impl DesktopApp {
    fn new(folder: &Path) -> Self {
        Self {
            title: window_title(folder),
            folder: folder.display().to_string(),
            theme: EayTheme::dark(),
        }
    }
}

fn window_title(folder: &Path) -> String {
    match folder.file_name() {
        Some(name) => format!("{} - eay-code", name.to_string_lossy()),
        None => "eay-code".to_string(),
    }
}

impl EayApp for DesktopApp {
    type Msg = Msg;

    fn title(&self) -> &str {
        &self.title
    }

    fn window(&self) -> WindowConfig {
        WindowConfig::new()
            .size(1280.0, 800.0)
            .min_size(640.0, 400.0)
    }

    fn theme(&self) -> &EayTheme {
        &self.theme
    }

    fn on_system_theme(&mut self, dark: bool) {
        self.theme = if dark {
            EayTheme::dark()
        } else {
            EayTheme::light()
        };
    }

    fn view(&self, arena: &mut UiArena, theme: &EayTheme) -> NodeId {
        let t = theme;
        ui!(arena, t =>
            Column(
                w_full,
                h_full,
                items_center,
                justify_center,
                children: [Text(self.folder.as_str())],
            )
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_names_the_folder() {
        assert_eq!(window_title(Path::new("/work/my-app")), "my-app - eay-code");
        assert_eq!(window_title(Path::new("/")), "eay-code");
    }
}
