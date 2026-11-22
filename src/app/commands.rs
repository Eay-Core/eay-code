#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashCommand {
    Model(Option<String>),
    Agent(Option<String>),
    Team(Option<String>),
    Skill(Option<String>),
    Session(Option<String>),
    Project(Option<String>),
    Diff,
    Status,
    Clear,
    Help,
    Quit,
    Unknown(String),
}

#[derive(Debug, Clone, Copy)]
pub struct CommandSpec {
    pub name: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
}

pub const COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        name: "/model",
        usage: "/model [id]",
        description: "Switch active model or combo (auto, auto/coding, claude-..., etc.)",
    },
    CommandSpec {
        name: "/agent",
        usage: "/agent [name]",
        description: "Switch to a saved eay-gateway agent profile",
    },
    CommandSpec {
        name: "/team",
        usage: "/team [name|off]",
        description: "Bind or clear a saved team roster (x-eay-team)",
    },
    CommandSpec {
        name: "/skill",
        usage: "/skill [name|*|clear]",
        description: "Toggle active skills injected via x-eay-skills",
    },
    CommandSpec {
        name: "/session",
        usage: "/session [id]",
        description: "Browse or resume a saved gateway session (synced with eay-workspace)",
    },
    CommandSpec {
        name: "/project",
        usage: "/project [bind]",
        description: "Inspect or register current folder as an eay-gateway project",
    },
    CommandSpec {
        name: "/diff",
        usage: "/diff",
        description: "Show colorized git diff of uncommitted changes",
    },
    CommandSpec {
        name: "/status",
        usage: "/status",
        description: "Show gateway health, project, model, skills, and token usage",
    },
    CommandSpec {
        name: "/clear",
        usage: "/clear",
        description: "Start a fresh session in the current project",
    },
    CommandSpec {
        name: "/help",
        usage: "/help",
        description: "Show slash commands and keyboard shortcuts",
    },
    CommandSpec {
        name: "/quit",
        usage: "/quit",
        description: "Exit eay-code cleanly",
    },
];

pub fn parse_slash_command(input: &str) -> Option<SlashCommand> {
    let trimmed = input.trim();
    if !trimmed.starts_with('/') {
        return None;
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let cmd = parts.next()?.to_lowercase();
    let arg = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    Some(match cmd.as_str() {
        "/model" | "/m" => SlashCommand::Model(arg),
        "/agent" | "/a" => SlashCommand::Agent(arg),
        "/team" | "/t" => SlashCommand::Team(arg),
        "/skill" | "/skills" | "/s" => SlashCommand::Skill(arg),
        "/session" | "/sessions" | "/resume" => SlashCommand::Session(arg),
        "/project" | "/p" => SlashCommand::Project(arg),
        "/diff" => SlashCommand::Diff,
        "/status" => SlashCommand::Status,
        "/clear" | "/new" => SlashCommand::Clear,
        "/help" | "/?" => SlashCommand::Help,
        "/quit" | "/exit" | "/q" => SlashCommand::Quit,
        other => SlashCommand::Unknown(other.to_string()),
    })
}

pub fn matching_commands(prefix: &str) -> Vec<&'static CommandSpec> {
    let q = prefix.trim().to_lowercase();
    if !q.starts_with('/') {
        return Vec::new();
    }
    let token = q.split_whitespace().next().unwrap_or(&q);
    COMMAND_SPECS
        .iter()
        .filter(|spec| spec.name.starts_with(token))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slash_commands_with_and_without_args() {
        assert_eq!(parse_slash_command("hello world"), None);
        assert_eq!(
            parse_slash_command("/model"),
            Some(SlashCommand::Model(None))
        );
        assert_eq!(
            parse_slash_command("/model auto/coding"),
            Some(SlashCommand::Model(Some("auto/coding".into())))
        );
        assert_eq!(
            parse_slash_command("/skill *"),
            Some(SlashCommand::Skill(Some("*".into())))
        );
        assert_eq!(parse_slash_command("/diff"), Some(SlashCommand::Diff));
        assert_eq!(parse_slash_command("/exit"), Some(SlashCommand::Quit));
    }

    #[test]
    fn filters_command_suggestions() {
        let matches = matching_commands("/m");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "/model");
    }
}
