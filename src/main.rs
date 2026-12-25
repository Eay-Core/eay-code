mod headless;
mod launch;

use std::io::{self, IsTerminal};
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;

use eay_code_core::config::{CliArgs, RuntimeConfig};
use eay_code_core::gateway::GatewayClient;

use crate::launch::{choose_mode, Mode};

fn main() -> ExitCode {
    let cli = CliArgs::parse();
    if let Some(folder) = cli.folder.as_ref().filter(|folder| !folder.is_dir()) {
        eprintln!("eay-code: not a folder: {}", folder.display());
        return ExitCode::from(2);
    }

    let cfg = RuntimeConfig::load(&cli);
    let mode = choose_mode(&cli, io::stdin().is_terminal(), cfg!(feature = "desktop"));
    let result = match mode {
        Mode::Headless => run_headless(&cfg),
        Mode::Terminal => run_terminal(cfg),
        Mode::Desktop => run_desktop(&cfg),
    };
    result.unwrap_or_else(|err| {
        eprintln!("eay-code fatal error: {err:#}");
        ExitCode::FAILURE
    })
}

fn run_headless(cfg: &RuntimeConfig) -> Result<ExitCode> {
    let code = runtime()?.block_on(headless::run_headless(cfg, &gateway_client(cfg)));
    // Not a return: a read from stdin that never ends would keep the runtime alive.
    std::process::exit(code)
}

fn run_terminal(cfg: RuntimeConfig) -> Result<ExitCode> {
    let client = gateway_client(&cfg);
    runtime()?.block_on(eay_code_tui::run(cfg, client))?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(feature = "desktop")]
fn run_desktop(cfg: &RuntimeConfig) -> Result<ExitCode> {
    match eay_code_desktop::run(&cfg.cwd) {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(err) => {
            eprintln!("eay-code: cannot open the desktop app: {err}");
            eprintln!("Run `eay-code --tui` to use the terminal app instead.");
            Ok(ExitCode::FAILURE)
        }
    }
}

#[cfg(not(feature = "desktop"))]
fn run_desktop(_cfg: &RuntimeConfig) -> Result<ExitCode> {
    anyhow::bail!("this build has no desktop app; run `eay-code --tui`")
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

fn gateway_client(cfg: &RuntimeConfig) -> GatewayClient {
    GatewayClient::new(
        cfg.gateway_url.clone(),
        cfg.admin_token.clone(),
        cfg.virtual_key.clone(),
    )
}
