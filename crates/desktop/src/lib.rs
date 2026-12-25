//! The desktop app of eay-code.

mod agents;
mod app;
mod changes;
mod changes_view;
mod commands;
mod drafts;
mod editor;
mod files;
mod git;
mod jobs;
mod overlay;
mod store;
mod terminal;
mod theme;
mod tree;
mod view;
mod watch;

#[cfg(test)]
mod tests;

use std::path::Path;

use eayui_core::{run_app, EayError};

use crate::app::DesktopApp;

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
    run_app(DesktopApp::new(
        folder,
        store::default_file(),
        Box::new(jobs::open_window),
    ))?;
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
