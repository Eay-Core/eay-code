//! What the desktop app and the terminal app share: gateway client, config, sessions and
//! project detection. It must not depend on `eayui`, `ratatui` or `crossterm`.

pub mod config;
pub mod gateway;
pub mod session;
