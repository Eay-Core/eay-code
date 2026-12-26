//! The agents: which programs they are, and where they are installed. eay-code starts them as
//! they are. It does not read or change their sign-in, settings or network traffic.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::terminal::Launch;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Claude,
    Codex,
    /// The terminal app of eay-code itself, which uses eay-core.
    Eay,
}

/// Where the programs of [`Agent::ALL`] are. `None` is not installed.
pub type Found = [Option<PathBuf>; 3];

impl Agent {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Eay];

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Eay => "EAY",
        }
    }

    /// The official page that explains how to install it.
    pub fn install_page(self) -> &'static str {
        match self {
            Self::Claude => "https://code.claude.com/docs/en/setup",
            Self::Codex => "https://developers.openai.com/codex/cli",
            Self::Eay => "https://github.com/Eay-Core/eay-core",
        }
    }

    pub fn find(self) -> Option<PathBuf> {
        match self {
            Self::Claude => which::which("claude").ok(),
            Self::Codex => which::which("codex").ok(),
            Self::Eay => std::env::current_exe().ok(),
        }
    }

    pub fn find_all() -> Found {
        Self::ALL.map(Self::find)
    }

    /// The program's own way to go on with an earlier session, if it has one.
    fn resume(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("--resume"),
            Self::Codex => Some("resume"),
            Self::Eay => None,
        }
    }

    pub fn can_resume(self) -> bool {
        self.resume().is_some()
    }

    pub fn launch(self, program: &Path, folder: &Path, resume: bool) -> Launch {
        let args = match self {
            Self::Eay => vec!["--tui".to_string()],
            _ => self
                .resume()
                .filter(|_| resume)
                .map(str::to_string)
                .into_iter()
                .collect(),
        };
        Launch {
            name: self.name().to_string(),
            program: program.to_path_buf(),
            args,
            folder: folder.to_path_buf(),
            line_breaks: self != Self::Eay,
            is_shell: false,
        }
    }
}

/// How a file is named in a prompt: `@` and its path below the open folder.
pub fn mention(root: &Path, file: &Path) -> String {
    let path = file.strip_prefix(root).unwrap_or(file);
    let path = path.to_string_lossy().replace('\\', "/");
    if path.contains(' ') {
        format!("@\"{path}\" ")
    } else {
        format!("@{path} ")
    }
}

/// Selected code for a prompt. It goes along as text, so unsaved edits are in it.
pub fn code(root: &Path, file: &Path, lines: (usize, usize), code: &str) -> String {
    let path = mention(root, file);
    let lines = if lines.0 == lines.1 {
        format!("line {}", lines.0)
    } else {
        format!("lines {}-{}", lines.0, lines.1)
    };
    let code = code.trim_end_matches('\n');
    format!("{path}{lines}:\n```\n{code}\n```\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_start_unchanged_and_resume_their_own_way() {
        let args = |agent: Agent, resume| {
            let launch = agent.launch(Path::new("x"), Path::new("/w"), resume);
            launch.args.join(" ")
        };
        assert_eq!(args(Agent::Claude, false), "");
        assert_eq!(args(Agent::Codex, false), "");
        assert_eq!(args(Agent::Claude, true), "--resume");
        assert_eq!(args(Agent::Codex, true), "resume");
        assert_eq!(args(Agent::Eay, false), "--tui");
    }

    #[test]
    fn mentions_use_the_path_in_the_folder() {
        let root = Path::new("w");
        assert_eq!(mention(root, &root.join("src").join("a.rs")), "@src/a.rs ");
        assert_eq!(mention(root, &root.join("a b.rs")), "@\"a b.rs\" ");
        assert_eq!(
            code(root, &root.join("a.rs"), (2, 3), "x\ny\n"),
            "@a.rs lines 2-3:\n```\nx\ny\n```\n"
        );
    }
}
