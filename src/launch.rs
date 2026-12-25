//! Decides which part of eay-code runs.

use eay_code_core::config::CliArgs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// One prompt, then exit. Never opens a window.
    Headless,
    Terminal,
    Desktop,
}

/// `has_desktop` is false in a build without the desktop app. Such a build opens the terminal
/// app instead.
pub fn choose_mode(cli: &CliArgs, stdin_is_terminal: bool, has_desktop: bool) -> Mode {
    if cli.prompt.is_some() {
        Mode::Headless
    } else if cli.tui {
        Mode::Terminal
    } else if has_desktop && cli.folder.is_some() {
        // File managers and other programs open a folder without a terminal on stdin.
        Mode::Desktop
    } else if !stdin_is_terminal {
        Mode::Headless
    } else if has_desktop {
        Mode::Desktop
    } else {
        Mode::Terminal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn mode(args: &[&str], stdin_is_terminal: bool, has_desktop: bool) -> Mode {
        let cli = CliArgs::parse_from([&["eay-code"], args].concat());
        choose_mode(&cli, stdin_is_terminal, has_desktop)
    }

    #[test]
    fn opens_the_desktop_app_by_default() {
        assert_eq!(mode(&[], true, true), Mode::Desktop);
        assert_eq!(mode(&["some/folder"], true, true), Mode::Desktop);
        assert_eq!(mode(&["some/folder"], false, true), Mode::Desktop);
    }

    #[test]
    fn a_prompt_or_piped_input_never_opens_a_window() {
        assert_eq!(mode(&["-p", "hi"], true, true), Mode::Headless);
        assert_eq!(
            mode(&["-p", "hi", "some/folder"], true, true),
            Mode::Headless
        );
        assert_eq!(mode(&["-p", "hi", "--tui"], true, true), Mode::Headless);
        assert_eq!(mode(&[], false, true), Mode::Headless);
        assert_eq!(mode(&["--json", "--yes"], false, true), Mode::Headless);
    }

    #[test]
    fn tui_opens_the_terminal_app() {
        assert_eq!(mode(&["--tui"], true, true), Mode::Terminal);
        assert_eq!(mode(&["--tui", "some/folder"], true, true), Mode::Terminal);
    }

    #[test]
    fn a_build_without_the_desktop_app_opens_the_terminal_app() {
        assert_eq!(mode(&[], true, false), Mode::Terminal);
        assert_eq!(mode(&["some/folder"], true, false), Mode::Terminal);
        assert_eq!(mode(&[], false, false), Mode::Headless);
    }
}
