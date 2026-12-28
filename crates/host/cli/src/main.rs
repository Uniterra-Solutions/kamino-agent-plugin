use std::process::ExitCode;
use std::str::FromStr;

use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::shapes::{Completeness, Network, RequestId, Scope};
use uniclaviger_host::{
    DEFAULT_CONFIG_ID, Host, HostClock, HostCommand, HostConfig, HostRequest, RealTaskRunner,
    SystemClock, TerminalHostIo,
};
use uniclaviger_store::LocalStore;
use uniclaviger_terminal::StdioTerminal;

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

fn non_blank(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn choose_override(flag: Option<String>, env: Option<String>) -> Option<String> {
    flag.and_then(non_blank).or_else(|| env.and_then(non_blank))
}

fn build_config(
    rpc_url: Option<String>,
    portfolio_url: Option<String>,
    metrics_url: Option<String>,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> HostConfig {
    let rpc_url = choose_override(rpc_url, env_lookup("UNICLAVIGER_RPC_URL"));
    let portfolio_url = choose_override(portfolio_url, env_lookup("UNICLAVIGER_PORTFOLIO_URL"));
    let metrics_url = choose_override(metrics_url, env_lookup("UNICLAVIGER_METRICS_URL"));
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
    config
}

fn usage() -> &'static str {
    "usage: uniclaviger <bind|view|show|unbind|clear|query> [--json] [--network <mainnet-beta|devnet|testnet>] [--config <id>] [--rpc-url <mainnet-rpc-url>] [--portfolio-url <mainnet-portfolio-api-url>] [--metrics-url <mainnet-metrics-api-url>]\n       uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow> [--market <account> --reserve <account>] [--obligation <account>] [--wallet <address>] [--json] [--network <mainnet-beta>] [--config <id>] [--rpc-url <mainnet-rpc-url>] [--signer-socket <path>] [--simulate-only] [--execute --confirm-digest <64 hex>]\n       uniclaviger deposit-collateral --liquidity-base-units <u64>\n       uniclaviger withdraw-collateral (--collateral-base-units <u64> | --all)\n       uniclaviger repay --liquidity-base-units <u64>\n       uniclaviger borrow --liquidity-base-units <u64>\n       uniclaviger --version"
}

fn run() -> Result<ExitCode, &'static str> {
    let position_args: Vec<String> = std::env::args().skip(1).collect();
    if bridge_cli::is_bridge_invocation(&position_args) {
        return Ok(bridge_cli::run_from_env());
    }
    if position_cli::is_position_invocation(&position_args) {
        return Ok(position_cli::run_from_env());
    }
    let mut json = false;
    let mut network = Network::MainnetBeta;
    let mut config_id = DEFAULT_CONFIG_ID.to_string();
    let mut rpc_url: Option<String> = None;
    let mut portfolio_url: Option<String> = None;
    let mut metrics_url: Option<String> = None;
    let mut command: Option<String> = None;
    let mut show_version = false;
    let mut write_flags_used = false;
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
            "--signer-socket" => {
                let Some(_value) = args.next() else {
                    return Err("missing signer socket path");
                };
                write_flags_used = true;
            }
            "--market" => {
                let Some(_value) = args.next() else {
                    return Err("missing market account");
                };
                write_flags_used = true;
            }
            "--obligation" => {
                let Some(_value) = args.next() else {
                    return Err("missing obligation account");
                };
                write_flags_used = true;
            }
            "--reserve" => {
                let Some(_value) = args.next() else {
                    return Err("missing reserve account");
                };
                write_flags_used = true;
            }
            "--liquidity-base-units" => {
                let Some(_value) = args.next() else {
                    return Err("missing liquidity base units");
                };
                write_flags_used = true;
            }
            "--collateral-base-units" => {
                let Some(_value) = args.next() else {
                    return Err("missing collateral base units");
                };
                write_flags_used = true;
            }
            "--all" => {
                write_flags_used = true;
            }
            "--wallet" => {
                let Some(_value) = args.next() else {
                    return Err("missing wallet address");
                };
                write_flags_used = true;
            }
            "--confirm-digest" => {
                let Some(_value) = args.next() else {
                    return Err("missing confirmation digest");
                };
                write_flags_used = true;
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
        println!("uniclaviger {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }

    let Some(command) = command else {
        eprintln!("{}", usage());
        return Ok(ExitCode::from(2));
    };
    let clock = SystemClock;
    let store =
        LocalStore::at_default_location().map_err(|_| "local setting location is unavailable")?;
    let config = build_config(rpc_url, portfolio_url, metrics_url, |key| {
        std::env::var(key).ok()
    });
    let mode = if json {
        OutputMode::Json
    } else {
        OutputMode::Text
    };
    let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
    let scope = Scope::new(config_id, network);

    if write_flags_used {
        return Err("unsupported option");
    }
    let command = match command.as_str() {
        "bind" => HostCommand::Bind,
        "view" | "show" => HostCommand::View,
        "unbind" | "clear" => HostCommand::Unbind,
        "query" | "positions" => HostCommand::Query,
        _ => return Err("unsupported command"),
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
    use super::{build_config, choose_override};
    use uniclaviger_host::HostConfig;

    #[test]
    fn endpoint_override_uses_nonblank_flag_then_nonblank_env_then_none() {
        assert_eq!(
            choose_override(
                Some("  https://flag.example/rpc  ".to_string()),
                Some("https://env.example/rpc".to_string()),
            ),
            Some("https://flag.example/rpc".to_string())
        );
        assert_eq!(
            choose_override(None, Some("  https://env.example/rpc  ".to_string())),
            Some("https://env.example/rpc".to_string())
        );
        assert_eq!(
            choose_override(
                Some("   ".to_string()),
                Some("https://env.example/rpc".to_string()),
            ),
            Some("https://env.example/rpc".to_string())
        );
        assert_eq!(
            choose_override(Some(String::new()), Some("   ".to_string())),
            None
        );
        assert_eq!(choose_override(None, None), None);
    }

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
