use std::process::ExitCode;

use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::shapes::{Completeness, RequestId, Scope};
use uniclaviger_host::{
    Host, HostClock, HostCommand, HostConfig, HostRequest, RealTaskRunner, SystemClock,
    TerminalHostIo,
};
use uniclaviger_store::LocalStore;
use uniclaviger_terminal::{
    RootCommand, RootHelpTopic, RootParseOutcome, StdioTerminal, parse_root_argv, show_help,
    show_version,
};

mod bridge_cli;
mod position_cli;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn build_config(
    rpc_url: Option<String>,
    portfolio_url: Option<String>,
    metrics_url: Option<String>,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> HostConfig {
    let rpc_env = env_lookup("UNICLAVIGER_RPC_URL");
    let portfolio_env = env_lookup("UNICLAVIGER_PORTFOLIO_URL");
    let metrics_env = env_lookup("UNICLAVIGER_METRICS_URL");
    HostConfig::standard().with_cli_endpoint_candidates(
        rpc_url.as_deref(),
        rpc_env.as_deref(),
        portfolio_url.as_deref(),
        portfolio_env.as_deref(),
        metrics_url.as_deref(),
        metrics_env.as_deref(),
    )
}

fn run() -> Result<ExitCode, &'static str> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match parse_root_argv(&argv) {
        RootParseOutcome::Help(topic) => {
            print!("{}", show_help(topic));
            Ok(ExitCode::SUCCESS)
        }
        RootParseOutcome::Version => {
            print!("{}", show_version());
            Ok(ExitCode::SUCCESS)
        }
        RootParseOutcome::MissingCommand => {
            eprint!("{}", show_help(RootHelpTopic::Root));
            Ok(ExitCode::from(2))
        }
        RootParseOutcome::Syntax(error) => Err(error.message()),
        RootParseOutcome::LateSyntax(error) => {
            LocalStore::at_default_location()
                .map_err(|_| "local setting location is unavailable")?;
            Err(error.message())
        }
        RootParseOutcome::Bridge => Ok(bridge_cli::run_from_env(&argv)),
        RootParseOutcome::Position => Ok(position_cli::run_from_env(&argv)),
        RootParseOutcome::Command(parsed) => run_command(parsed),
    }
}

fn run_command(parsed: uniclaviger_terminal::ParsedRootCommand) -> Result<ExitCode, &'static str> {
    let clock = SystemClock;
    let store =
        LocalStore::at_default_location().map_err(|_| "local setting location is unavailable")?;
    let rpc_url = parsed.rpc_url().map(str::to_string);
    let portfolio_url = parsed.portfolio_url().map(str::to_string);
    let metrics_url = parsed.metrics_url().map(str::to_string);
    let config = build_config(rpc_url, portfolio_url, metrics_url, |key| {
        std::env::var(key).ok()
    });
    let mode = if parsed.json() {
        OutputMode::Json
    } else {
        OutputMode::Text
    };
    let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
    let scope = Scope::new(parsed.config_id().to_string(), parsed.network());
    let command = match parsed.command() {
        RootCommand::Bind => HostCommand::Bind,
        RootCommand::View => HostCommand::View,
        RootCommand::Unbind => HostCommand::Unbind,
        RootCommand::Query => HostCommand::Query,
    };

    let mut tasks = RealTaskRunner::live(store, &config);
    let terminal = StdioTerminal;
    let mut io = TerminalHostIo::new(terminal);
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
        uniclaviger_host::HostStatus::Reported => match outcome.report {
            Some(report) if report.status == Completeness::Error => 1,
            _ => 0,
        },
        _ => 1,
    };
    Ok(ExitCode::from(code))
}

#[cfg(test)]
mod tests {
    use super::build_config;
    use uniclaviger_host::HostConfig;

    #[test]
    fn config_resolution_prefers_flag_then_env_then_default_and_ignores_blank() {
        let default = HostConfig::standard();
        assert_eq!(build_config(None, None, None, |_| None), default);
        assert_eq!(
            build_config(Some("   ".to_string()), None, None, |_| Some(
                "  ".to_string()
            ),),
            default
        );
        assert_eq!(
            build_config(None, None, None, |key| match key {
                "UNICLAVIGER_RPC_URL" => Some("  https://env.example/rpc  ".to_string()),
                _ => None,
            }),
            HostConfig::standard().with_rpc_url("https://env.example/rpc")
        );
        assert_eq!(
            build_config(
                Some("https://flag.example/rpc".to_string()),
                None,
                None,
                |key| match key {
                    "UNICLAVIGER_RPC_URL" => Some("https://env.example/rpc".to_string()),
                    _ => None,
                },
            ),
            HostConfig::standard().with_rpc_url("https://flag.example/rpc")
        );
        assert_eq!(
            build_config(Some(" ".to_string()), None, None, |key| match key {
                "UNICLAVIGER_RPC_URL" => Some("https://env.example/rpc".to_string()),
                _ => None,
            },),
            HostConfig::standard().with_rpc_url("https://env.example/rpc")
        );
        assert_eq!(
            build_config(None, None, Some("   ".to_string()), |key| match key {
                "UNICLAVIGER_METRICS_URL" => Some("  ".to_string()),
                _ => None,
            }),
            default
        );
        assert_eq!(
            build_config(None, None, None, |key| match key {
                "UNICLAVIGER_METRICS_URL" => Some("  https://env.example/metrics  ".to_string()),
                _ => None,
            }),
            HostConfig::standard().with_metrics_url("https://env.example/metrics")
        );
        assert_eq!(
            build_config(None, None, None, |key| match key {
                "UNICLAVIGER_PORTFOLIO_URL" =>
                    Some("  https://env.example/portfolio  ".to_string()),
                _ => None,
            }),
            HostConfig::standard().with_portfolio_url("https://env.example/portfolio")
        );
        assert_eq!(
            build_config(
                None,
                Some("https://flag.example/portfolio".to_string()),
                None,
                |key| match key {
                    "UNICLAVIGER_PORTFOLIO_URL" =>
                        Some("https://env.example/portfolio".to_string()),
                    _ => None,
                },
            ),
            HostConfig::standard().with_portfolio_url("https://flag.example/portfolio")
        );
        assert_eq!(
            build_config(
                None,
                None,
                Some("https://flag.example/metrics".to_string()),
                |key| match key {
                    "UNICLAVIGER_METRICS_URL" => Some("https://env.example/metrics".to_string()),
                    _ => None,
                },
            ),
            HostConfig::standard().with_metrics_url("https://flag.example/metrics")
        );
    }
}
