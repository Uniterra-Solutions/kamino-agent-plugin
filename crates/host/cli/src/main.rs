use std::process::ExitCode;
use std::str::FromStr;

use kamino_agent_data::contracts::OutputMode;
use kamino_agent_data::shapes::{Completeness, Network, RequestId, Scope};
use kamino_agent_host::{
    DEFAULT_CONFIG_ID, Host, HostClock, HostCommand, HostConfig, HostRequest, RealTaskRunner,
    SystemClock, TerminalHostIo,
};
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_terminal::StdioTerminal;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn usage() -> &'static str {
    "usage: kamino-agent <bind|view|show|unbind|clear|query> [--json] [--network <mainnet-beta|devnet|testnet>] [--config <id>] [--rpc-url <mainnet-rpc-url>] [--portfolio-url <mainnet-portfolio-api-url>] [--metrics-url <mainnet-metrics-api-url>]\n       kamino-agent --version"
}

fn run() -> Result<ExitCode, &'static str> {
    let mut json = false;
    let mut network = Network::MainnetBeta;
    let mut config_id = DEFAULT_CONFIG_ID.to_string();
    let mut rpc_url: Option<String> = None;
    let mut portfolio_url: Option<String> = None;
    let mut metrics_url: Option<String> = None;
    let mut command: Option<String> = None;
    let mut show_version = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--version" | "-V" | "version" => show_version = true,
            "--network" => {
                let Some(value) = args.next() else {
                    return Err("missing network name");
                };
                network = Network::from_str(&value).map_err(|_| "unsupported network name")?;
            }
            "--config" => {
                let Some(value) = args.next() else {
                    return Err("missing configuration id");
                };
                if value.is_empty() {
                    return Err("configuration id must not be empty");
                }
                config_id = value;
            }
            "--rpc-url" => {
                let Some(value) = args.next() else {
                    return Err("missing mainnet RPC endpoint");
                };
                rpc_url = Some(value);
            }
            "--portfolio-url" => {
                let Some(value) = args.next() else {
                    return Err("missing mainnet portfolio API endpoint");
                };
                portfolio_url = Some(value);
            }
            "--metrics-url" => {
                let Some(value) = args.next() else {
                    return Err("missing mainnet metrics API endpoint");
                };
                metrics_url = Some(value);
            }
            "--help" | "-h" | "help" => {
                println!("{}", usage());
                return Ok(ExitCode::SUCCESS);
            }
            _ if arg.starts_with('-') => {
                return Err("unsupported option");
            }
            _ => {
                if command.is_some() {
                    // Never echo positional input to avoid leaking pasted secrets.
                    return Err("unexpected extra argument");
                }
                command = Some(arg);
            }
        }
    }

    if show_version {
        println!("kamino-agent {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }

    let Some(command) = command else {
        eprintln!("{}", usage());
        return Ok(ExitCode::from(2));
    };
    let command = match command.as_str() {
        "bind" => HostCommand::Bind,
        "view" | "show" => HostCommand::View,
        "unbind" | "clear" => HostCommand::Unbind,
        "query" | "positions" => HostCommand::Query,
        _ => return Err("unsupported command"),
    };

    let clock = SystemClock;
    let store =
        LocalStore::at_default_location().map_err(|_| "local setting location is unavailable")?;
    let rpc_url = rpc_url.or_else(|| std::env::var("KAMINO_RPC_URL").ok());
    let portfolio_url = portfolio_url.or_else(|| std::env::var("KAMINO_PORTFOLIO_URL").ok());
    let metrics_url = metrics_url.or_else(|| std::env::var("KAMINO_METRICS_URL").ok());
    let mut config = HostConfig::standard();
    if let Some(url) = rpc_url {
        config = config.with_rpc_url(url);
    }
    if let Some(url) = portfolio_url {
        config = config.with_portfolio_url(url);
    }
    if let Some(url) = metrics_url {
        config = config.with_metrics_url(url);
    }
    let mut tasks = RealTaskRunner::live(store, &config);
    let terminal = StdioTerminal;
    let mut io = TerminalHostIo::new(terminal);
    let mode = if json {
        OutputMode::Json
    } else {
        OutputMode::Text
    };
    let scope = Scope::new(config_id, network);
    let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
    let request = HostRequest {
        request_id,
        scope,
        command,
        mode,
    };
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, config);
        host.run(request)
    };

    let code = match outcome.status {
        kamino_agent_host::HostStatus::Reported => match outcome.report {
            Some(report) if report.status == Completeness::Error => 1,
            _ => 0,
        },
        _ => 1,
    };
    Ok(ExitCode::from(code))
}
