use std::path::{Path, PathBuf};

use clap::Parser;
use serde::{Deserialize, Serialize};

pub const DEFAULT_GATEWAY_URL: &str = "http://127.0.0.1:20130";
pub const DEFAULT_MODEL: &str = "auto";

/// Coding app with a desktop window, a terminal app and a headless mode.
#[derive(Debug, Parser, Clone)]
#[command(
    name = "eay-code",
    version,
    about = "Coding app with a desktop window, a terminal app and a headless mode"
)]
pub struct CliArgs {
    /// Folder to work in (default: the current folder)
    #[arg(value_name = "FOLDER")]
    pub folder: Option<PathBuf>,

    /// Open the terminal app instead of the desktop app
    #[arg(long = "tui")]
    pub tui: bool,

    /// Prompt for non-interactive headless one-shot mode (reads stdin if piped)
    #[arg(short = 'p', long = "prompt")]
    pub prompt: Option<String>,

    /// Base URL of the local or remote eay-gateway daemon
    #[arg(long = "gateway", env = "EAY_GATEWAY_URL")]
    pub gateway_url: Option<String>,

    /// Default model, combo, or agent (e.g. auto, auto/coding, agent/builder, cc/claude-sonnet-4-5)
    #[arg(short = 'm', long = "model", env = "EAY_MODEL")]
    pub model: Option<String>,

    /// Shorthand for --model agent/<name>
    #[arg(long = "agent")]
    pub agent: Option<String>,

    /// Bind a saved gateway team roster (x-eay-team)
    #[arg(long = "team")]
    pub team: Option<String>,

    /// Comma-separated skills to inject (e.g. concise,frontend-design or *)
    #[arg(long = "skills", env = "EAY_SKILLS")]
    pub skills: Option<String>,

    /// Gateway admin token (x-admin-token)
    #[arg(long = "token", env = "EAY_ADMIN_TOKEN")]
    pub admin_token: Option<String>,

    /// Gateway virtual API key (Authorization: Bearer gw-sk-...)
    #[arg(long = "key", env = "EAY_VIRTUAL_KEY")]
    pub virtual_key: Option<String>,

    /// Explicit gateway project ID (prj_...) instead of auto-detecting cwd
    #[arg(long = "project")]
    pub project_id: Option<String>,

    /// Resume a specific session ID, or pass without value to pick latest session
    #[arg(long = "resume", num_args = 0..=1, default_missing_value = "")]
    pub resume: Option<String>,

    /// Output structured JSON in headless mode (-p)
    #[arg(long = "json")]
    pub json: bool,

    /// Auto-approve gateway tool approval prompts in headless mode (-p)
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Disable automatic provider failover for this request
    #[arg(long = "no-failover")]
    pub no_failover: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct FileConfig {
    pub gateway_url: Option<String>,
    pub admin_token: Option<String>,
    pub virtual_key: Option<String>,
    pub default_model: Option<String>,
    pub default_team: Option<String>,
    pub default_skills: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub gateway_url: String,
    pub admin_token: String,
    pub virtual_key: String,
    pub model: String,
    pub team_id: Option<String>,
    pub skills: Vec<String>,
    pub explicit_project_id: Option<String>,
    pub resume: Option<String>,
    pub prompt: Option<String>,
    pub json_output: bool,
    pub auto_approve: bool,
    pub no_failover: bool,
    pub cwd: PathBuf,
}

impl RuntimeConfig {
    pub fn load(cli: &CliArgs) -> Self {
        let file_cfg = load_file_config(default_config_path().as_deref());
        Self::from_parts(cli, &file_cfg)
    }

    pub fn from_parts(cli: &CliArgs, file_cfg: &FileConfig) -> Self {
        let gateway_url = cli
            .gateway_url
            .clone()
            .or_else(|| file_cfg.gateway_url.clone())
            .unwrap_or_else(|| DEFAULT_GATEWAY_URL.to_string())
            .trim_end_matches('/')
            .to_string();

        let admin_token = cli
            .admin_token
            .clone()
            .or_else(|| file_cfg.admin_token.clone())
            .unwrap_or_default();

        let virtual_key = cli
            .virtual_key
            .clone()
            .or_else(|| file_cfg.virtual_key.clone())
            .unwrap_or_default();

        let model = if let Some(agent) = &cli.agent {
            let trimmed = agent.trim();
            if trimmed.starts_with("agent/") {
                trimmed.to_string()
            } else {
                format!("agent/{trimmed}")
            }
        } else {
            cli.model
                .clone()
                .or_else(|| file_cfg.default_model.clone())
                .unwrap_or_else(|| DEFAULT_MODEL.to_string())
        };

        let team_id = cli.team.clone().or_else(|| file_cfg.default_team.clone());

        let skills = if let Some(raw) = &cli.skills {
            parse_skill_list(raw)
        } else {
            file_cfg.default_skills.clone().unwrap_or_default()
        };

        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let cwd = match &cli.folder {
            // Without the `\\?\` prefix that Windows adds, which git and eay-core do not expect.
            Some(folder) => dunce::canonicalize(folder).unwrap_or_else(|_| cwd.join(folder)),
            None => cwd,
        };

        Self {
            gateway_url,
            admin_token,
            virtual_key,
            model,
            team_id,
            skills,
            explicit_project_id: cli.project_id.clone(),
            resume: cli.resume.clone(),
            prompt: cli.prompt.clone(),
            json_output: cli.json,
            auto_approve: cli.yes,
            no_failover: cli.no_failover,
            cwd,
        }
    }
}

pub fn parse_skill_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().trim_start_matches('+').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn default_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("eay-code").join("config.toml"))
}

pub fn load_file_config(path: Option<&Path>) -> FileConfig {
    let Some(path) = path else {
        return FileConfig::default();
    };
    let Ok(contents) = std::fs::read_to_string(path) else {
        return FileConfig::default();
    };
    toml::from_str(&contents).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_skills_and_strips_plus_prefix() {
        assert_eq!(
            parse_skill_list("+concise, frontend-design, , *"),
            vec!["concise", "frontend-design", "*"]
        );
    }

    #[test]
    fn cli_flags_override_file_config() {
        let cli = CliArgs::parse_from([
            "eay-code",
            "--gateway",
            "http://127.0.0.1:9999/",
            "--agent",
            "builder",
            "--skills",
            "concise,rust",
            "-p",
            "hello",
            "--yes",
        ]);
        let file = FileConfig {
            gateway_url: Some("http://127.0.0.1:20130".to_string()),
            default_model: Some("auto/coding".to_string()),
            ..Default::default()
        };
        let cfg = RuntimeConfig::from_parts(&cli, &file);
        assert_eq!(cfg.gateway_url, "http://127.0.0.1:9999");
        assert_eq!(cfg.model, "agent/builder");
        assert_eq!(cfg.skills, vec!["concise", "rust"]);
        assert_eq!(cfg.prompt.as_deref(), Some("hello"));
        assert!(cfg.auto_approve);
    }

    #[test]
    fn folder_argument_replaces_the_current_folder() {
        let load = |args: &[&str]| {
            RuntimeConfig::from_parts(&CliArgs::parse_from(args), &FileConfig::default()).cwd
        };
        let here = std::env::current_dir().unwrap();
        assert_eq!(load(&["eay-code"]), here);
        assert_eq!(load(&["eay-code", "src"]).file_name().unwrap(), "src");
        assert_eq!(load(&["eay-code", "src/.."]).file_name(), here.file_name());
    }
}
